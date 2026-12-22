use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use openidea_plugin::{
    Error, ProcessOutput,
    mock::MockHost,
    views::{ViewEvent, Views},
};
use rust_crate_manager::Panel;
use serde_json::{Value, json};

const MEMBERS: usize = 40;
const SHARED: usize = 60;
const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

struct Project {
    files: Vec<(String, String)>,
    metadata: String,
}

fn project() -> Project {
    let members: Vec<_> = (0..MEMBERS).map(|i| format!("member{i:02}")).collect();
    let shared: Vec<_> = (0..SHARED).map(|i| format!("shared{i:02}")).collect();
    let uses: String = shared
        .iter()
        .map(|name| format!("{name}.workspace = true\n"))
        .collect();
    let declarations: String = shared
        .iter()
        .map(|name| format!("{name} = \"1\"\n"))
        .collect();
    let mut files = vec![(
        "Cargo.toml".to_owned(),
        format!("[workspace]\nmembers = {members:?}\n\n[workspace.dependencies]\n{declarations}"),
    )];
    let mut lock = String::new();
    for name in &shared {
        lock.push_str(&format!(
            "[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nsource = \"{REGISTRY}\"\n\n"
        ));
    }
    let mut packages = vec![];
    let mut nodes = vec![];
    let specs: Vec<_> = shared
        .iter()
        .map(|name| {
            json!({"name":name,"source":REGISTRY,"req":"^1","features":[],
                "optional":false,"uses_default_features":true})
        })
        .collect();
    let edges: Vec<_> = shared
        .iter()
        .map(|name| json!({"pkg":name,"dep_kinds":[{"kind":null,"target":null}]}))
        .collect();
    for member in &members {
        files.push((
            format!("{member}/Cargo.toml"),
            format!(
                "[package]\nname = \"{member}\"\nversion = \"0.1.0\"\n\n[dependencies]\n{uses}"
            ),
        ));
        lock.push_str(&format!(
            "[[package]]\nname = \"{member}\"\nversion = \"0.1.0\"\ndependencies = {shared:?}\n\n"
        ));
        packages.push(json!({"id":member,"name":member,"version":"0.1.0",
            "manifest_path":format!("/project/{member}/Cargo.toml"),"dependencies":specs}));
        nodes.push(json!({"id":member,"deps":edges}));
    }
    for name in &shared {
        packages.push(json!({"id":name,"name":name,"version":"1.0.0",
            "manifest_path":format!("/registry/{name}/Cargo.toml"),"source":REGISTRY,"dependencies":[]}));
        nodes.push(json!({"id":name,"deps":[]}));
    }
    files.push(("Cargo.lock".to_owned(), lock));
    let metadata = json!({"workspace_root":"/project","workspace_members":members,
        "packages":packages,"resolve":{"nodes":nodes}})
    .to_string();
    Project { files, metadata }
}

fn host(project: &Project) -> MockHost {
    let host = MockHost::install().with_capabilities(&["project.read", "process:cargo"]);
    host.set_project_root(Some("/project"));
    for (path, text) in &project.files {
        host.add_file(path, text);
    }
    let metadata = project.metadata.clone();
    host.on_process("cargo", move |args, _| match args[0].as_str() {
        "metadata" => Ok(ProcessOutput {
            status: Some(0),
            stdout: metadata.clone(),
            stderr: String::new(),
        }),
        _ => Err(Error::Failed("not installed".into())),
    });
    host
}

fn request(c: &mut Criterion, name: &str, message: Value) {
    let project = project();
    let message = message.to_string();
    c.bench_function(name, |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                panel
                    .handle(
                        "crates",
                        ViewEvent::Message(message.clone()),
                        &host.invocation(),
                    )
                    .unwrap();
                let replies = host.view_messages();
                assert!(replies[0].1.starts_with('>'), "{}", replies[0].1);
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

fn load_workspace(c: &mut Criterion) {
    request(c, "load workspace", json!({"op":"workspace"}));
}

fn preview_removal(c: &mut Criterion) {
    request(
        c,
        "preview removal",
        json!({"op":"preview","action":"remove","destination":"root","name":"shared00",
            "members":[],"kind":"normal"}),
    );
}

criterion_group!(benches, load_workspace, preview_removal);
criterion_main!(benches);
