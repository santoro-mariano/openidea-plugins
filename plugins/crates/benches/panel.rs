use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use openidea_plugin::{
    Error, ProcessOutput,
    mock::MockHost,
    views::{ViewEvent, Views},
};
use rust_crate_manager::{Panel, altered_by_cargo};
use serde_json::{Value, json};

const MEMBERS: usize = 40;
const SHARED: usize = 60;
const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

struct Project {
    files: Vec<(String, String)>,
    metadata: String,
    /// Cargo refuses the dependency graph, as while a crate is not downloaded.
    no_graph: bool,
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
    Project {
        files,
        metadata,
        no_graph: false,
    }
}

/// `project()` with two members that pin a crate of their own.
fn pinned() -> Project {
    let mut project = project();
    let mut metadata: Value = serde_json::from_str(&project.metadata).unwrap();
    for i in 0..2 {
        let (_, manifest) = &mut project.files[i + 1];
        manifest.push_str("pinned = \"=1.0.0\"\n");
        let package = &mut metadata["packages"][i]["dependencies"];
        package.as_array_mut().unwrap().push(
            json!({"name":"pinned","source":REGISTRY,"req":"=1.0.0","features":[],
                "optional":false,"uses_default_features":true}),
        );
        let node = &mut metadata["resolve"]["nodes"][i]["deps"];
        node.as_array_mut()
            .unwrap()
            .push(json!({"pkg":"pinned","dep_kinds":[{"kind":null,"target":null}]}));
    }
    metadata["packages"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"pinned","name":"pinned","version":"1.0.0",
            "manifest_path":"/registry/pinned/Cargo.toml","source":REGISTRY,"dependencies":[]}));
    let nodes = metadata["resolve"]["nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id":"pinned","deps":[]}));
    let (_, lock) = project.files.last_mut().unwrap();
    lock.push_str(&format!(
        "[[package]]\nname = \"pinned\"\nversion = \"1.0.0\"\nsource = \"{REGISTRY}\"\n"
    ));
    project.metadata = metadata.to_string();
    project
}

fn host(project: &Project) -> MockHost {
    let host =
        MockHost::install().with_capabilities(&["project.read", "process:cargo", "project.write"]);
    host.set_project_root(Some("/project"));
    for (path, text) in &project.files {
        host.add_file(path, text);
    }
    let metadata = project.metadata.clone();
    run_cargo(&host, metadata, project.no_graph);
    host
}

/// Makes the fake Cargo answer with this graph.
fn run_cargo(host: &MockHost, metadata: String, no_graph: bool) {
    host.on_process("cargo", move |args, _| match args[0].as_str() {
        "metadata" if no_graph && !args.iter().any(|a| a == "--no-deps") => {
            Err(Error::Failed("offline".into()))
        }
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

/// Every version comes from Cargo.lock.
fn load_workspace_without_the_dependency_graph(c: &mut Criterion) {
    let mut project = project();
    let mut metadata: Value = serde_json::from_str(&project.metadata).unwrap();
    metadata["resolve"] = Value::Null;
    project.metadata = metadata.to_string();
    project.no_graph = true;
    c.bench_function("load workspace without the dependency graph", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &json!({"op":"workspace"}));
                assert_eq!(reply["resolved"], false);
                let deps = reply["deps"].as_array().unwrap();
                assert!(deps.iter().all(|dep| dep["version"] == "1.0.0"), "{reply}");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The last change left a record, which is compared with every file.
fn load_workspace_with_an_undo_record(c: &mut Criterion) {
    let project = with_new_line();
    c.bench_function("load workspace with an undo record", |bencher| {
        bencher.iter_batched(
            || {
                let (host, mut panel, plan) = planned(&project, &update());
                let applied = apply(&host, &mut panel, &plan);
                assert_eq!(applied["undo"], "", "{applied}");
                (host, Panel::default())
            },
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &json!({"op":"workspace"}));
                assert_eq!(reply["canUndo"], true);
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

fn preview_removal(c: &mut Criterion) {
    request(
        c,
        "preview removal",
        json!({"op":"preview","action":"remove","destination":"root","name":"shared00",
            "members":[],"kind":"normal"}),
    );
}

/// One `cargo remove` for each member. The declaration at the root is Cargo's to drop.
fn preview_a_removal_from_every_member(c: &mut Criterion) {
    let project = project();
    let members: Vec<_> = (0..MEMBERS).map(|i| format!("member{i:02}")).collect();
    let message = json!({"op":"preview","action":"remove","destination":"member","name":"shared00",
        "members":members,"kind":"normal"});
    c.bench_function("preview a removal from every member", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                assert!(reply["error"].is_null(), "{reply}");
                let commands = reply["preview"].as_str().unwrap();
                let removals = commands
                    .lines()
                    .filter(|line| line.starts_with("$ cargo remove shared00 -p member"));
                assert_eq!(removals.count(), MEMBERS, "{reply}");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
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

/// Another member pins the crate, so its entry joins the change.
fn preview_with_another_pin(c: &mut Criterion) {
    let project = pinned();
    let message = json!({"op":"preview","action":"upgrade","name":"pinned","version":"1.1.0",
        "members":["member00"],"kind":"normal"});
    c.bench_function("preview with another pin", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                let summary = reply["summary"].as_str().unwrap();
                assert!(summary.contains("in member01"), "{reply}");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The root does not declare the crate, and the member has no entry yet.
fn preview_an_install_for_a_new_member(c: &mut Criterion) {
    let project = pinned();
    let message = json!({"op":"preview","action":"add","name":"pinned","version":"1.0.0",
        "members":["member02"],"kind":"normal"});
    c.bench_function("preview an install for a new member", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                let commands = reply["preview"].as_str().unwrap();
                let add = "cargo add pinned@=1.0.0 --default-features -p member02";
                assert!(commands.contains(add), "{reply}");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The workspace shares the crate and one member pins it, so both change.
fn preview_workspace_update_with_another_pin(c: &mut Criterion) {
    let mut project = project();
    let (_, root) = &mut project.files[0];
    *root = root.replace("shared00 = \"1\"", "shared00 = \"=1.0.0\"");
    let (_, manifest) = &mut project.files[1];
    *manifest = manifest.replace("shared00.workspace = true", "shared00 = \"=1.0.0\"");
    let mut metadata: Value = serde_json::from_str(&project.metadata).unwrap();
    for member in 0..MEMBERS {
        metadata["packages"][member]["dependencies"][0]["req"] = json!("=1.0.0");
    }
    project.metadata = metadata.to_string();
    let name = "preview workspace update with another pin";
    c.bench_function(name, |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &update());
                let summary = reply["summary"].as_str().unwrap();
                assert!(summary.contains("from =1.0.0 to =2.0.0"), "{reply}");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// One own and one inherited entry, with a feature for both.
fn preview_own_and_inherited(c: &mut Criterion) {
    let mut project = project();
    let (_, manifest) = &mut project.files[1];
    *manifest = manifest.replace("shared00.workspace = true", "shared00 = \"1\"");
    let message = json!({"op":"preview","action":"upgrade","name":"shared00","version":"1.1.0",
        "members":["member00","member01"],"kind":"normal","features":["extra"]});
    c.bench_function("preview own and inherited", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                assert_eq!(
                    reply["files"],
                    json!({"member01/Cargo.toml":"member01"}),
                    "{reply}"
                );
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The root patches one crate, and one member has an open range of another, so
/// the change reads every requirement, the patches and Cargo.lock.
fn preview_beside_a_patch(c: &mut Criterion) {
    let mut project = project();
    let (_, root) = &mut project.files[0];
    root.push_str("\n[patch.crates-io]\nshared01 = { path = \"../shared01\" }\n");
    let (_, manifest) = &mut project.files[1];
    *manifest = manifest.replace("shared00.workspace = true", "shared00 = \">=1\"");
    let mut metadata: Value = serde_json::from_str(&project.metadata).unwrap();
    metadata["packages"][0]["dependencies"][0]["req"] = json!(">=1");
    project.metadata = metadata.to_string();
    let message = json!({"op":"preview","action":"update","destination":"root","name":"shared00",
        "version":"1.1.0","members":[],"kind":"normal"});
    c.bench_function("preview beside a patch", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                assert_eq!(reply["quick"], false, "{reply}");
                let summary = reply["summary"].as_str().unwrap();
                assert!(
                    summary.ends_with("may also move shared00 in member00."),
                    "{reply}"
                );
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// A member gets a crate that the others have and that a fork in a folder fits
/// too, so the crates.io package moves first. Cargo.lock lists many packages, and
/// each one's dependencies are read to find who else is on the old version.
fn preview_beside_a_fork_that_fits(c: &mut Criterion) {
    let mut project = project();
    let (_, manifest) = &mut project.files[1];
    *manifest = manifest.replace("shared00.workspace = true\n", "");
    let mut metadata: Value = serde_json::from_str(&project.metadata).unwrap();
    for list in ["/packages/0/dependencies", "/resolve/nodes/0/deps"] {
        let list = metadata.pointer_mut(list).unwrap();
        list.as_array_mut().unwrap().remove(0);
    }
    project.metadata = metadata.to_string();
    let (_, lock) = project.files.last_mut().unwrap();
    *lock = lock
        .replacen("[\"shared00\", ", "[", 1)
        .replace("[\"shared00\",", "[\"shared00 1.0.0\",");
    lock.push_str("[[package]]\nname = \"shared00\"\nversion = \"1.1.0\"\n\n");
    for i in 0..500 {
        lock.push_str(&format!(
            "[[package]]\nname = \"deep{i:03}\"\nversion = \"1.0.0\"\nsource = \"{REGISTRY}\"\n\
             dependencies = [\"shared00 1.1.0\", \"shared01\", \"shared02\"]\n\n"
        ));
    }
    let message = json!({"op":"preview","action":"add","name":"shared00",
        "version":"1.1.0","members":["member00"],"kind":"normal"});
    c.bench_function("preview beside a fork that fits", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                let commands = reply["preview"].as_str().unwrap();
                let first = commands.find("--precise 1.1.0");
                let tree = commands.find("cargo tree");
                assert!(first.is_some() && first < tree, "{reply}");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// Nobody inherits the declaration, so Cargo picks the version, and every other
/// member has an entry of its own that can move.
fn preview_an_inherit_that_cargo_resolves(c: &mut Criterion) {
    let mut project = project();
    for (_, manifest) in &mut project.files[1..=MEMBERS] {
        *manifest = manifest.replace("shared00.workspace = true", "shared00 = \"1\"");
    }
    let (_, manifest) = &mut project.files[1];
    *manifest = manifest.replace("shared00 = \"1\"\n", "");
    let mut metadata: Value = serde_json::from_str(&project.metadata).unwrap();
    for list in ["/packages/0/dependencies", "/resolve/nodes/0/deps"] {
        let list = metadata.pointer_mut(list).unwrap();
        list.as_array_mut().unwrap().remove(0);
    }
    project.metadata = metadata.to_string();
    let (_, lock) = project.files.last_mut().unwrap();
    *lock = lock.replacen("[\"shared00\", ", "[", 1);
    let message = json!({"op":"preview","action":"add","destination":"workspace","name":"shared00",
        "version":"1.0.0","members":["member00"],"kind":"normal"});
    c.bench_function("preview an inherit that Cargo resolves", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                let summary = reply["summary"].as_str().unwrap();
                assert!(
                    summary.ends_with(
                        "Cargo picks the version and may move other entries of shared00."
                    ),
                    "{reply}"
                );
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// Every crate of the workspace, each looked up in Cargo.lock to name it.
fn preview_update_all(c: &mut Criterion) {
    let project = project();
    let specs: Vec<_> = (0..SHARED).map(|i| format!("shared{i:02}@1.0.0")).collect();
    let message = json!({"op":"preview","action":"updateAll","scope":"","specs":specs});
    let last = format!("-p shared{:02}@1.0.0", SHARED - 1);
    c.bench_function("preview update all", |bencher| {
        bencher.iter_batched(
            || (host(&project), Panel::default()),
            |(host, mut panel)| {
                let reply = send(&host, &mut panel, &message);
                assert!(
                    reply["preview"].as_str().unwrap().contains(&last),
                    "{reply}"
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

fn planned(project: &Project, message: &Value) -> (MockHost, Panel, Value) {
    let host = host(project);
    let mut panel = Panel::default();
    let plan = send(&host, &mut panel, message);
    (host, panel, plan)
}

/// The lockfile already has every member on the new version, as Cargo leaves it.
/// The versions before the change come from the graph.
fn with_new_line() -> Project {
    let mut project = project();
    let (_, lock) = project.files.last_mut().unwrap();
    *lock = lock.replace("[\"shared00\",", "[\"shared00 2.0.0\",");
    lock.push_str(&format!(
        "[[package]]\nname = \"shared00\"\nversion = \"2.0.0\"\nsource = \"{REGISTRY}\"\n"
    ));
    project
}

fn apply_and_undo(c: &mut Criterion) {
    let project = with_new_line();
    c.bench_function("apply and undo", |bencher| {
        bencher.iter_batched(
            || planned(&project, &update()),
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

/// Every member inherits the crate, so the check at the end reads all manifests.
fn apply_a_shared_removal(c: &mut Criterion) {
    let project = project();
    let message = json!({"op":"preview","action":"remove","destination":"root","name":"shared00",
        "members":[],"kind":"normal"});
    c.bench_function("apply a shared removal", |bencher| {
        bencher.iter_batched(
            || planned(&project, &message),
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert!(applied["error"].is_null(), "{applied}");
                assert_eq!(applied["unchanged"], false);
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The graph has the new version once the change is done, so every member that
/// inherits the crate is compared and named.
fn apply_that_moves_the_members(c: &mut Criterion) {
    let project = with_new_line();
    let mut after: Value = serde_json::from_str(&project.metadata).unwrap();
    for package in after["packages"].as_array_mut().unwrap() {
        if package["name"] == "shared00" {
            package["version"] = json!("2.0.0");
        }
        for dependency in package["dependencies"].as_array_mut().unwrap() {
            if dependency["name"] == "shared00" {
                dependency["req"] = json!("^2");
            }
        }
    }
    let after = after.to_string();
    let members: Vec<_> = (0..MEMBERS).map(|i| format!("member{i:02}")).collect();
    let moves = format!("Also moved shared00 to 2.0.0 in {}.", members.join(", "));
    c.bench_function("apply that moves the members", |bencher| {
        bencher.iter_batched(
            || {
                let planned = planned(&project, &update());
                run_cargo(&planned.0, after.clone(), false);
                planned
            },
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert!(applied["error"].is_null(), "{applied}");
                assert_eq!(applied["moves"], moves, "{applied}");
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// One `cargo add` for each pin, then the check of the lockfile. The mock cannot
/// change a file while a command runs, so neither command fails here, and the
/// lockfile and both manifests have the result from the start.
fn update_two_pins(c: &mut Criterion) {
    let mut project = pinned();
    for (_, manifest) in &mut project.files[1..3] {
        *manifest = manifest.replace("pinned = \"=1.0.0\"", "pinned = \"=1.1.0\"");
    }
    let (_, lock) = project.files.last_mut().unwrap();
    *lock = lock
        .replacen("[\"shared00\",", "[\"pinned\", \"shared00\",", 2)
        .replace(
            "name = \"pinned\"\nversion = \"1.0.0\"",
            "name = \"pinned\"\nversion = \"1.1.0\"",
        );
    let message = json!({"op":"preview","action":"upgrade","name":"pinned","version":"1.1.0",
        "members":["member00","member01"],"kind":"normal"});
    c.bench_function("update two pins", |bencher| {
        bencher.iter_batched(
            || planned(&project, &message),
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert!(applied["error"].is_null(), "{applied}");
                let runs = host.process_runs();
                let changes = runs.iter().filter(|run| {
                    run.args[0] != "metadata" && !run.args.iter().any(|a| a == "--dry-run")
                });
                assert_eq!(changes.count(), 2);
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The first of two `cargo add` fails and its entry still has the old requirement,
/// so the change stops there. The mock cannot write the new one meanwhile, which
/// would let the second run after the same check.
fn failed_add_before_another(c: &mut Criterion) {
    let project = pinned();
    let message = json!({"op":"preview","action":"upgrade","name":"pinned","version":"1.1.0",
        "members":["member00","member01"],"kind":"normal"});
    c.bench_function("failed add before another", |bencher| {
        bencher.iter_batched(
            || {
                let planned = planned(&project, &message);
                planned.0.on_process("cargo", |_, _| {
                    Ok(ProcessOutput {
                        status: Some(101),
                        stdout: String::new(),
                        stderr: "the add failed".into(),
                    })
                });
                planned
            },
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert_eq!(applied["error"], "the add failed");
                assert_eq!(applied["unchanged"], true);
                let runs = host.process_runs();
                let adds = runs.iter().filter(|run| {
                    run.args[0] == "add" && !run.args.iter().any(|a| a == "--dry-run")
                });
                assert_eq!(adds.count(), 1);
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The member has the crate from crates.io and from a repository, and a patch
/// supplies the first one. Both packages fit, so their sources are compared. The
/// manifest has the new requirement from the start, as the mock writes none.
fn apply_beside_an_own_source(c: &mut Criterion) {
    let own = "git+https://example.com/own";
    let patch = "git+https://example.com/patch";
    let mut project = project();
    let (_, root) = &mut project.files[0];
    root.push_str("\n[patch.crates-io]\nshared00 = { git = \"https://example.com/patch\" }\n");
    let (_, manifest) = &mut project.files[1];
    *manifest = manifest.replace("shared00.workspace = true", "shared00 = \"1.1.0\"");
    manifest.push_str(
        "\n[dev-dependencies]\nmine = { package = \"shared00\", git = \"https://example.com/own\" }\n",
    );
    let mut metadata: Value = serde_json::from_str(&project.metadata).unwrap();
    let dependencies = &mut metadata["packages"][0]["dependencies"];
    dependencies.as_array_mut().unwrap().push(
        json!({"name":"shared00","rename":"mine","source":own,"req":"*","kind":"dev","features":[],
            "optional":false,"uses_default_features":true}),
    );
    project.metadata = metadata.to_string();
    let (_, lock) = project.files.last_mut().unwrap();
    *lock = lock
        .replacen(
            "[\"shared00\",",
            "[\"shared00 1.1.0\", \"shared00 1.2.0\",",
            1,
        )
        .replace("[\"shared00\",", "[\"shared00 1.0.0\",");
    for (version, source) in [("1.1.0", patch), ("1.2.0", own)] {
        lock.push_str(&format!(
            "[[package]]\nname = \"shared00\"\nversion = \"{version}\"\nsource = \"{source}#0a1b2c3d\"\n\n"
        ));
    }
    let message = json!({"op":"preview","action":"upgrade","name":"shared00","version":"1.1.0",
        "members":["member00"],"kind":"normal"});
    c.bench_function("apply beside an own source", |bencher| {
        bencher.iter_batched(
            || planned(&project, &message),
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert!(applied["error"].is_null(), "{applied}");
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
            || planned(&project, &update()),
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert!(
                    applied["error"].as_str().unwrap().contains("locked no"),
                    "{applied}"
                );
                assert_eq!(applied["unchanged"], true);
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

/// The lockfile stays as it is, so the check at the end runs Cargo once more and
/// then fails.
fn apply_that_cannot_reach_the_version(c: &mut Criterion) {
    let project = project();
    let message = json!({"op":"preview","action":"update","destination":"root","name":"shared00",
        "version":"1.1.0","members":[],"kind":"normal"});
    c.bench_function("apply that cannot reach the version", |bencher| {
        bencher.iter_batched(
            || planned(&project, &message),
            |(host, mut panel, plan)| {
                let applied = apply(&host, &mut panel, &plan);
                assert_eq!(
                    applied["error"], "Cargo kept shared00 1.0.0 for member00, not 1.1.0.",
                    "{applied}"
                );
                (host, panel)
            },
            BatchSize::PerIteration,
        );
    });
}

fn tell_an_edit_from_cargo(c: &mut Criterion) {
    let project = project();
    let (_, before) = &project.files[1];
    let after = format!("# by hand\n{before}");
    let altered = || altered_by_cargo(before, &after, &[["dependencies", "shared00"]]);
    // So every comparison runs.
    assert!(!altered());
    c.bench_function("tell an edit from Cargo", |b| b.iter(altered));
}

criterion_group!(
    benches,
    load_workspace,
    load_workspace_without_the_dependency_graph,
    load_workspace_with_an_undo_record,
    preview_removal,
    preview_a_removal_from_every_member,
    preview_update,
    preview_with_another_pin,
    preview_an_install_for_a_new_member,
    preview_workspace_update_with_another_pin,
    preview_own_and_inherited,
    preview_beside_a_patch,
    preview_beside_a_fork_that_fits,
    preview_an_inherit_that_cargo_resolves,
    preview_update_all,
    apply_and_undo,
    apply_a_shared_removal,
    apply_that_moves_the_members,
    update_two_pins,
    failed_add_before_another,
    apply_beside_an_own_source,
    failed_apply,
    apply_that_cannot_reach_the_version,
    tell_an_edit_from_cargo
);
criterion_main!(benches);
