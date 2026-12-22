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
    let host =
        MockHost::install().with_capabilities(&["project.read", "process:cargo", "project.write"]);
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
        "audit" => Err(Error::Failed("not installed".into())),
        _ => Ok(ProcessOutput {
            status: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        }),
    });
    host
}

/// The reply to one request, of those the panel has sent so far.
fn send(host: &MockHost, panel: &mut Panel, message: &Value) -> Value {
    panel
        .handle(
            "crates",
            ViewEvent::Message(message.to_string()),
            &host.invocation(),
        )
        .unwrap();
    let replies = host.view_messages();
    let reply = &replies.last().unwrap().1;
    let body = reply.strip_prefix('>').unwrap_or_else(|| panic!("{reply}"));
    serde_json::from_str(body.split_once('\n').unwrap().0).unwrap()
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

/// A breaking update of a shared crate: the requirement is rewritten.
fn update() -> Value {
    json!({"op":"preview","action":"update","destination":"root","name":"shared00",
        "version":"2.0.0","members":[],"kind":"normal"})
}

fn preview_update(c: &mut Criterion) {
    let project = project();
    c.bench_function("preview update", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &update());
                assert!(
                    reply["preview"]
                        .as_str()
                        .unwrap()
                        .contains("--precise 2.0.0")
                );
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// Applies the previewed update, confirmed as the review dialog does.
fn apply(host: &MockHost, panel: &mut Panel, plan: &Value) -> Value {
    let confirmed = format!("review:apply:{}", plan["token"].as_str().unwrap());
    panel
        .handle(
            "cargo-review",
            ViewEvent::Message(confirmed),
            &host.invocation(),
        )
        .unwrap();
    send(host, panel, &json!({"op":"apply","token":plan["token"]}))
}

fn planned(project: &Project) -> (MockHost, Panel, Value) {
    let host = host(project);
    let mut panel = Panel::default();
    let plan = send(&host, &mut panel, &update());
    (host, panel, plan)
}

/// The lockfile already holds the new line, so the lock step finds it.
fn apply_and_undo(c: &mut Criterion) {
    let mut project = project();
    let (_, lock) = project.files.last_mut().unwrap();
    lock.push_str(&format!(
        "[[package]]\nname = \"shared00\"\nversion = \"2.0.0\"\nsource = \"{REGISTRY}\"\n"
    ));
    c.bench_function("apply and undo", |bencher| {
        bencher.iter_batched(
            || planned(&project),
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert!(applied["error"].is_null(), "{applied}");
                assert_eq!(applied["undo"], "");
                let undone = send(&host, &mut panel, &json!({"op":"undo"}));
                assert_eq!(undone["undone"], true);
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// Nothing resolves the new line, so the apply fails and restores the manifest.
fn failed_apply(c: &mut Criterion) {
    let project = project();
    c.bench_function("failed apply", |bencher| {
        bencher.iter_batched(
            || planned(&project),
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert!(
                    applied["error"].as_str().unwrap().contains("locked no"),
                    "{applied}"
                );
                assert_eq!(applied["diff"], "No changes.");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

criterion_group!(
    benches,
    load_workspace,
    preview_removal,
    preview_update,
    apply_and_undo,
    failed_apply
);
criterion_main!(benches);
