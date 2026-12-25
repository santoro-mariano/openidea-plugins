use super::*;
#[test]
fn app_review_routes_only_dialog_events() {
    let host = openidea_plugin::mock::MockHost::install();
    let mut panel = Panel::default();
    let mut send = |view, text: &str| {
        panel
            .handle(view, ViewEvent::Message(text.into()), &host.invocation())
            .unwrap();
    };
    send("crates", "review:open");
    assert_eq!(host.revealed_views(), ["cargo-review"]);
    send("cargo-review", "review:ready");
    send("crates", "review:data:{}");
    send("cargo-review", r#"{"op":"apply"}"#);
    send("cargo-review", "review:apply:abc");
    panel
        .handle(
            "cargo-review",
            ViewEvent::Other {
                kind: "closed".into(),
                data: "null".into(),
            },
            &host.invocation(),
        )
        .unwrap();
    assert_eq!(
        host.view_messages(),
        [
            ("cargo-review".into(), "review:data:null".into()),
            ("crates".into(), "review:apply:abc".into()),
            ("cargo-review".into(), "review:close".into()),
            ("crates".into(), "review:closed".into()),
        ]
    );
    assert!(panel.pending.is_none());
}

/// What the plugin posts when the review dialog has loaded.
fn dialog_data(h: &MockHost, p: &mut Panel) -> Value {
    let before = h.view_messages().len();
    p.handle(
        "cargo-review",
        ViewEvent::Message("review:ready".into()),
        &h.invocation(),
    )
    .unwrap();
    let messages = h.view_messages();
    assert_eq!(messages.len(), before + 1, "{messages:?}");
    let (view, message) = messages.last().unwrap();
    assert_eq!(view, "cargo-review");
    serde_json::from_str(message.strip_prefix("review:data:").unwrap()).unwrap()
}

#[test]
fn the_dialog_shows_the_plan_that_apply_will_run() {
    let h = fixture();
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    assert_eq!(dialog_data(&h, &mut p), plan);
    // The page cannot send the dialog another text.
    let sent = h.view_messages().len();
    let other = ViewEvent::Message(r#"review:data:{"summary":"other"}"#.into());
    p.handle("crates", other, &h.invocation()).unwrap();
    assert_eq!(h.view_messages().len(), sent);

    // A dialog of another project, then this one again.
    h.set_project_root(Some("/other"));
    assert_eq!(dialog_data(&h, &mut p), Value::Null);
    h.set_project_root(None);
    assert_eq!(dialog_data(&h, &mut p), Value::Null);
    h.set_project_root(Some("/project"));
    assert_eq!(dialog_data(&h, &mut p), plan);

    let next = preview(&h, &mut p, membership(json!({"b":true}))).unwrap();
    assert_eq!(dialog_data(&h, &mut p), next);
    call(&h, &mut p, json!({"op":"cancel"})).unwrap();
    assert_eq!(dialog_data(&h, &mut p), Value::Null);

    let plan = preview(&h, &mut p, remove()).unwrap();
    apply(&h, &mut p, &plan).unwrap();
    assert_eq!(dialog_data(&h, &mut p), Value::Null);
    // A refused preview drops the one before.
    preview(&h, &mut p, membership(json!({"a":false}))).unwrap_err();
    assert_eq!(dialog_data(&h, &mut p), Value::Null);
}

#[test]
fn docs_use_the_ide_browser() {
    let host = openidea_plugin::mock::MockHost::install();
    let mut panel = Panel::default();
    for url in [
        "https://docs.rs/serde",
        "file:///etc/passwd",
        "https://a@b.com",
        "https://bad host",
    ] {
        panel
            .handle(
                "test",
                ViewEvent::Message(format!("docs:{url}")),
                &host.invocation(),
            )
            .unwrap();
    }
    assert_eq!(host.opened_urls(), ["https://docs.rs/serde"]);
    assert!(panel.pending.is_none());
}

#[test]
fn search_uses_host_http_without_a_process() {
    let host = openidea_plugin::mock::MockHost::install()
        .with_capabilities(&["project.read", "net:crates.io"]);
    host.set_project_root(Some("/project"));
    host.on_fetch(|req| {
        assert_eq!(
            req.url,
            "https://crates.io/api/v1/crates?per_page=25&q=a%26b"
        );
        Ok(openidea_plugin::HttpResponse {
            status: 200,
            body: br#"{"crates":[{"id":"sample","max_version":"1.0.0"}]}"#.to_vec(),
            ..Default::default()
        })
    });
    Panel::default()
        .handle(
            "crates",
            ViewEvent::Message(r#"{"op":"search","query":"a&b"}"#.into()),
            &host.invocation(),
        )
        .unwrap();
    assert_eq!(host.view_messages().len(), 1);
    assert!(host.process_runs().is_empty());
    assert!(host.view_messages()[0].1.contains("sample"));
}

use openidea_plugin::{HttpResponse, ProcessOutput, mock::MockHost};
use workspace::{LOCK, ROOT};

mod editor;
mod quick;
mod real_cargo;
mod undo;
use real_cargo::Fixture;
pub use real_cargo::{sync_in, sync_out};

const ROOT_TEXT: &str = "[workspace]\r\nmembers=['a','b']\r\n[workspace.dependencies]\r\nsample='1'\r\nunused={git='https://example.org'}\r\n";
const A: &str = "[dependencies]\nsample.workspace=true\nsample_utils = '1'\n";
const REG: &str = "registry+https://github.com/rust-lang/crates.io-index";

fn metadata() -> Value {
    let dep = json!({"name":"sample","source":REG,"req":"^1","features":["std"],"optional":false,"uses_default_features":true});
    json!({"workspace_root":"/project","workspace_members":["a","b"],"resolve":null,
        "packages":[{"id":"a","name":"a","version":"0.1.0","manifest_path":"/project/a/Cargo.toml","dependencies":[dep]},
                    {"id":"b","name":"b","version":"0.1.0","manifest_path":"/project/b/Cargo.toml","dependencies":[]}]})
}
fn process(host: &MockHost, metadata: Value, fail: bool) {
    host.on_process("cargo", move |args, _| {
        let meta = args[0] == "metadata";
        if meta && !args.iter().any(|a| a == "--no-deps") && metadata["resolve"].is_null() {
            return Err(Error::Failed("offline".into()));
        }
        let failed = !meta && fail;
        Ok(ProcessOutput {
            status: Some(if failed { 1 } else { 0 }),
            stdout: if meta {
                metadata.to_string()
            } else {
                String::new()
            },
            stderr: if failed { "resolution failed" } else { "ok" }.into(),
        })
    });
}
fn fixture() -> MockHost {
    let h = MockHost::install().with_capabilities(&[
        "project.read",
        "process:cargo",
        "project.write",
        "net:crates.io",
    ]);
    h.set_project_root(Some("/project"));
    h.add_file(ROOT, ROOT_TEXT);
    h.add_file("a/Cargo.toml", A);
    h.add_file("b/Cargo.toml", "[dependencies]\n");
    h.add_file(LOCK,&format!("[[package]]\nname='sample'\nversion='1.0.0-beta.1'\nsource='{REG}'\n[[package]]\nname='a'\nversion='0.1.0'\ndependencies=['sample']\n"));
    process(&h, metadata(), false);
    h
}
fn call(h: &MockHost, p: &mut Panel, msg: Value) -> Outcome<Value> {
    let text = p.exchange(&msg.to_string(), &h.invocation())?;
    let (line, done) = text[1..].split_once('\n').unwrap();
    assert_eq!(done, "{\"done\":true}\n");
    Ok(serde_json::from_str(line).unwrap())
}
fn preview(h: &MockHost, p: &mut Panel, mut msg: Value) -> Outcome<Value> {
    msg["op"] = json!("preview");
    call(h, p, msg)
}
/// What the review dialog sends when the user confirms.
fn confirm(h: &MockHost, p: &mut Panel, token: &Value) {
    let message = format!("review:apply:{}", token.as_str().unwrap());
    p.handle("cargo-review", ViewEvent::Message(message), &h.invocation())
        .unwrap();
}
fn apply(h: &MockHost, p: &mut Panel, plan: &Value) -> Outcome<Value> {
    confirm(h, p, &plan["token"]);
    call(h, p, json!({"op":"apply","token":plan["token"]}))
}
fn read(h: &MockHost, path: &str) -> String {
    h.invocation().project().unwrap().read_file(path).unwrap()
}
/// The text on disk, whatever an editor holds.
fn disk(h: &MockHost, path: &str) -> String {
    let bytes = h.invocation().project().unwrap().read_bytes(path).unwrap();
    String::from_utf8(bytes).unwrap()
}
fn membership(changes: Value) -> Value {
    json!({"action":"membership","key":"sample","name":"sample","changes":changes})
}
fn remove() -> Value {
    json!({"action":"remove","destination":"root","name":"sample","members":[],"kind":"normal"})
}

#[test]
fn workspace_scope_and_offline_lock() {
    let h = fixture();
    let mut p = Panel::default();
    let info = call(&h, &mut p, json!({"op":"workspace"})).unwrap();
    assert_eq!(info["resolved"], false);
    assert_eq!(info["workspaceDeps"][0]["inheritors"], json!(["a"]));
    assert_eq!(info["workspaceDeps"][1]["git"], true);
    assert_eq!(info["workspaceDeps"][0]["version"], "1.0.0-beta.1");
    h.add_file(
        LOCK,
        &format!(
            "{}[[package]]\nname='sample'\nversion='2.0.0'\nsource='{REG}'\n",
            read(&h, LOCK)
        ),
    );
    let info = call(&h, &mut p, json!({"op":"workspace"})).unwrap();
    assert_eq!(info["deps"][0]["version"], "");
}
#[test]
fn registry_only_and_stable_after_beta() {
    let h = fixture();
    let mut m = metadata();
    let mut private = m["packages"][0]["dependencies"][0].clone();
    private["source"] = json!("git+https://example.org");
    private["name"] = json!("private");
    m["packages"][0]["dependencies"]
        .as_array_mut()
        .unwrap()
        .push(private);
    process(&h, m, false);
    h.on_fetch(|req| {
        assert_eq!(
            req.url,
            "https://crates.io/api/v1/crates?per_page=50&ids%5B%5D=sample"
        );
        Ok(HttpResponse {
            status: 200,
            body: br#"{"crates":[{"id":"sample","max_stable_version":"1.0.0"}]}"#.to_vec(),
            ..Default::default()
        })
    });
    let result = call(&h, &mut Panel::default(), json!({"op":"updates"})).unwrap();
    assert_eq!(result["updates"][0]["latest"], "1.0.0");
    assert_eq!(result["updates"].as_array().unwrap().len(), 1);
}
#[test]
fn version_features_and_optional_links() {
    let h = fixture();
    h.on_fetch(|_|Ok(HttpResponse{status:200,body:br#"{"crate":{"homepage":"https://example.org"},"versions":[{"num":"2","yanked":true},{"num":"1","yanked":false,"features":{"std":[],"default":["std"]}}]}"#.to_vec(),..Default::default()}));
    let data = registry::details("sample", false).unwrap();
    let d = &data["details"];
    assert_eq!(d["versions"].as_array().unwrap().len(), 1);
    assert_eq!(d["versions"][0]["features"], json!(["default", "std"]));
    assert_eq!(d["versions"][0]["defaults"], json!(["std"]));
    assert_eq!(d["docs"], "https://docs.rs/sample");
    assert_eq!(d["homepage"], "https://example.org");
    assert!(d["repository"].is_null());
}

#[test]
fn membership_edits_are_staged_and_reversible() {
    for fail in [true, false] {
        let h = fixture();
        process(&h, metadata(), fail);
        let mut p = Panel::default();
        let plan = preview(&h, &mut p, membership(json!({"a":false,"b":true}))).unwrap();
        assert_eq!(
            plan["files"],
            json!({"a/Cargo.toml":"a","b/Cargo.toml":"b"})
        );
        assert_eq!(read(&h, "a/Cargo.toml"), A);
        let result = apply(&h, &mut p, &plan).unwrap();
        assert_eq!(result["error"].is_string(), fail);
        assert_eq!(read(&h, "a/Cargo.toml").contains("workspace"), fail);
        assert!(read(&h, "a/Cargo.toml").contains("sample_utils"));
        assert_ne!(read(&h, "b/Cargo.toml").contains("workspace"), fail);
        assert_eq!(read(&h, ROOT), ROOT_TEXT);
        assert!(apply(&h, &mut p, &plan).is_err());
    }
}
#[test]
fn block_special_direct_and_stale_toggles() {
    let h = fixture();
    let mut p = Panel::default();
    for changes in [
        json!({}),
        json!({"a":true}),
        json!({"b":false}),
        json!({"x":true}),
        json!({"a":1}),
    ] {
        assert!(preview(&h, &mut p, membership(changes)).is_err());
    }
    let mut m = metadata();
    m["packages"][0]["dependencies"][0]["optional"] = json!(true);
    m["packages"][1]["dependencies"] = m["packages"][0]["dependencies"].clone();
    process(&h, m, false);
    for member in ["a", "b"] {
        assert!(preview(&h, &mut p, membership(json!({member:false}))).is_err());
    }
}

#[test]
fn removal_preserves_direct_dependencies_and_targets() {
    let h = fixture();
    h.add_file("a/Cargo.toml","[dependencies]\nsample='2'\n[target.'cfg(unix)'.build-dependencies.sample]\nworkspace=true\n[dev-dependencies]\nsample={ workspace=true, features=[\n 'std',\n] }");
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    assert_eq!(plan["confirmation"], "Remove from workspace");
    assert_eq!(plan["inheritors"], json!(["a"]));
    assert!(
        plan["preview"]
            .as_str()
            .unwrap()
            .starts_with("--- Cargo.toml\n+++ Cargo.toml\n@@")
    );
    assert_eq!(read(&h, ROOT), ROOT_TEXT);
    assert!(apply(&h, &mut p, &plan).unwrap()["error"].is_null());
    assert_eq!(read(&h, ROOT), ROOT_TEXT.replace("sample='1'\r\n", ""));
    let a = read(&h, "a/Cargo.toml");
    assert!(a.contains("sample='2'") && !a.contains("workspace=true"));
}
#[test]
fn stale_wrong_and_canceled_previews_never_write() {
    let h = fixture();
    let mut p = Panel::default();
    let first = preview(&h, &mut p, remove()).unwrap();
    call(&h, &mut p, json!({"op":"cancel"})).unwrap();
    assert!(apply(&h, &mut p, &first).is_err());
    let _second = preview(&h, &mut p, remove()).unwrap();
    assert!(apply(&h, &mut p, &first).is_err());
    for path in [LOCK, "b/Cargo.toml"] {
        let plan = preview(&h, &mut p, remove()).unwrap();
        h.add_file(path, "# changed\n");
        assert!(apply(&h, &mut p, &plan).unwrap_err().contains("changed"));
    }
    assert_eq!(read(&h, ROOT), ROOT_TEXT);
}
#[test]
fn batch_and_single_update_dry_runs() {
    let h = fixture();
    let mut p = Panel::default();
    let spec = "sample@1.0.0-beta.1";
    for (scope, specs) in [
        ("b", json!([spec])),
        ("", json!([])),
        ("", json!(["--help"])),
        ("", json!(["unused@1.0.0"])),
    ] {
        assert!(
            preview(
                &h,
                &mut p,
                json!({"action":"updateAll","scope":scope,"specs":specs})
            )
            .is_err()
        );
    }
    let plan = preview(
        &h,
        &mut p,
        json!({"action":"updateAll","scope":":workspace","specs":[spec,spec]}),
    )
    .unwrap();
    assert_eq!(
        h.process_runs().last().unwrap().args,
        ["update", "-p", spec, "--dry-run"]
    );
    apply(&h, &mut p, &plan).unwrap();
    assert_eq!(
        h.process_runs().last().unwrap().args,
        ["update", "-p", spec]
    );
    preview(&h,&mut p,json!({"action":"update","name":"sample","kind":"normal","destination":"root","version":"1.0.1"})).unwrap();
    assert_eq!(
        h.process_runs().last().unwrap().args,
        ["update", "-p", spec, "--precise", "1.0.1", "--dry-run"]
    );
}
#[test]
fn individual_actions_validate_and_preview() {
    let h = fixture();
    h.add_file("a/Cargo.toml", "[dependencies]\nsample = '1'\n");
    let mut p = Panel::default();
    let mut msg = json!({"action":"add","members":["a"],"name":"sample","kind":"normal","features":["std"],"defaults":false});
    preview(&h, &mut p, msg.clone()).unwrap();
    assert_eq!(
        h.process_runs().last().unwrap().args,
        [
            "add",
            "sample",
            "--no-default-features",
            "--features",
            "std",
            "-p",
            "a",
            "--dry-run"
        ]
    );
    msg["action"] = json!("remove");
    let plan = preview(&h, &mut p, msg.clone()).unwrap();
    assert_eq!(plan["confirmation"], "Remove dependency");
    assert_eq!(
        h.process_runs().last().unwrap().args,
        ["remove", "sample", "-p", "a", "--dry-run"]
    );
    msg["action"] = json!("add");
    for bad in ["--help", "../escape", "bad;cmd"] {
        msg["name"] = json!(bad);
        assert!(preview(&h, &mut p, msg.clone()).is_err());
    }
    assert!(call(&h, &mut p, json!({"op":"shell"})).is_err());
}
#[test]
fn shared_direct_and_root_install() {
    for dest in ["workspace", "member", "root"] {
        let h = fixture();
        let mut p = Panel::default();
        let name = if dest == "root" { "new_dep" } else { "sample" };
        if dest == "member" {
            // The fake Cargo writes no lockfile, so it has the result already.
            let lock = read(&h, LOCK).replace("['sample']", "['sample 1.0.0-beta.1']");
            h.add_file(LOCK, &format!("{lock}[[package]]\nname='sample'\nversion='1.2.3'\nsource='{REG}'\n[[package]]\nname='b'\nversion='0.1.0'\ndependencies=['sample 1.2.3']\n"));
        }
        let members = if dest == "root" {
            json!([])
        } else {
            json!(["b"])
        };
        let plan=preview(&h,&mut p,json!({"action":"add","name":name,"destination":dest,"members":members,"version":"1.2.3","kind":"normal","features":["std"]})).unwrap();
        let result = apply(&h, &mut p, &plan).unwrap();
        assert!(result["error"].is_null());
        if dest == "root" {
            assert!(read(&h, ROOT).contains("=1.2.3"));
            assert_eq!(read(&h, "b/Cargo.toml"), "[dependencies]\n");
        } else {
            let text = read(&h, "b/Cargo.toml");
            assert!(text.contains("std"));
            assert_eq!(text.contains("workspace"), dest == "workspace");
            assert_eq!(text.contains("=1.2.3"), dest == "member");
            assert_eq!(read(&h, ROOT), ROOT_TEXT);
        }
    }
}
#[test]
fn windows_paths_are_project_relative() {
    assert_eq!(
        workspace::relative("C:/my project", r"\\?\C:\my project\á\Cargo.toml").unwrap(),
        "á/Cargo.toml"
    );
    for path in [
        "/project2/Cargo.toml",
        "/project/../Cargo.toml",
        "/project/other",
    ] {
        assert!(workspace::relative("/project", path).is_err());
    }
}

#[test]
fn real_cargo_metadata_preview_and_removal() {
    use std::{fs, path::Path, process::Command};
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    fs::create_dir_all(&target).unwrap();
    let tmp = tempfile::Builder::new()
        .prefix("café project ")
        .tempdir_in(target)
        .unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let h =
        MockHost::install().with_capabilities(&["project.read", "process:cargo", "project.write"]);
    h.set_project_root(Some(dir.to_str().unwrap()));
    for name in ["a", "sample"] {
        fs::create_dir_all(dir.join(name).join("src")).unwrap();
        fs::write(dir.join(name).join("src/lib.rs"), "").unwrap();
        let mut manifest =
            format!("[package]\r\nname='{name}'\r\nversion='0.1.0'\r\nedition='2024'\r\n");
        if name == "a" {
            manifest.push_str("[dependencies]\r\nsample.workspace=true\r\n");
        }
        let path = format!("{name}/Cargo.toml");
        fs::write(dir.join(&path), &manifest).unwrap();
        h.add_file(&path, &manifest);
    }
    let root = "[workspace]\nmembers=['a','sample']\nresolver='3'\n[workspace.dependencies]\nsample={path='sample'}\n";
    fs::write(dir.join(ROOT), root).unwrap();
    h.add_file(ROOT, root);
    let run = move |args: &[String], _: Option<&str>| {
        let out = Command::new(env!("CARGO"))
            .args(args)
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        Ok(ProcessOutput {
            status: out.status.code(),
            stdout: String::from_utf8(out.stdout).unwrap(),
            stderr: String::from_utf8(out.stderr).unwrap(),
        })
    };
    assert_eq!(
        run(&words(&["generate-lockfile"]), None).unwrap().status,
        Some(0)
    );
    h.add_file(LOCK, &fs::read_to_string(tmp.path().join(LOCK)).unwrap());
    h.on_process("cargo", run);
    let path = tmp.path().join("a/Cargo.toml");
    let mut f = Fixture::with_folder(h, tmp, vec![ROOT, "a/Cargo.toml", LOCK]);
    let data = call(&f.host, &mut f.panel, json!({"op":"workspace"})).unwrap();
    assert_eq!(data["resolved"], true);
    assert_eq!(data["deps"][0]["shared"], true);
    assert_eq!(data["workspaceDeps"][0]["protected"]["sample"], "Self");
    let plan = preview(
        &f.host,
        &mut f.panel,
        json!({"action":"remove","members":["a"],"kind":"normal","name":"sample"}),
    )
    .unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("sample.workspace")
    );
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert!(
        !fs::read_to_string(&path)
            .unwrap()
            .contains("sample.workspace")
    );
}

#[test]
fn write_denied_and_cargo_denied() {
    let h = fixture().with_capabilities(&["project.read", "process:cargo"]);
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    let err = apply(&h, &mut p, &plan).unwrap();
    assert!(err["error"].as_str().unwrap().contains("project.write"));
    assert_eq!(read(&h, ROOT), ROOT_TEXT);
    let h = h.with_capabilities(&["project.read"]);
    assert!(
        call(&h, &mut p, json!({"op":"workspace"}))
            .unwrap_err()
            .contains("process:cargo")
    );
    assert!(
        call(&h, &mut p, json!({"op":"search","query":"a"}))
            .unwrap_err()
            .contains("net:crates.io")
    );
}
#[test]
fn preview_rejects_unsaved_manifest() {
    let h = fixture();
    h.add_file_bytes(ROOT, b"# different on disk\n");
    assert!(preview(&h, &mut Panel::default(), remove()).is_err());
}

#[test]
fn blocking_operations_use_background_budget() {
    let h = fixture();
    let mut p = Panel::default();
    call(&h, &mut p, json!({"op":"workspace"})).unwrap();
    assert!(call(&h, &mut p, json!({"op":"search","query":"sample"})).is_err());
    preview(&h, &mut p, remove()).unwrap();
    let titles: Vec<_> = h.tasks().iter().map(|t| t.title.clone()).collect();
    assert_eq!(
        titles,
        [
            "Read Cargo workspace",
            "Search crates.io",
            "Preview Cargo changes"
        ]
    );
    assert!(h.tasks().iter().all(|t| t.ended));
}
#[test]
fn malformed_lockfile_returns_error() {
    let h = fixture();
    h.add_file(LOCK, &format!("[[package]]\nsource='{REG}'"));
    assert!(call(&h, &mut Panel::default(), json!({"op":"workspace"})).is_err());
}
#[test]
fn root_package_alias_removal_preserves_direct_and_unrelated_keys() {
    let h = fixture();
    h.add_file(ROOT,"[package]\nname='a'\n[workspace.dependencies]\nrenamed={package='sample',version='1'}\n[dependencies]\nrenamed.workspace=true\nsample='2'\nother='3'");
    let mut meta = metadata();
    meta["packages"][0]["manifest_path"] = json!("/project/Cargo.toml");
    meta["packages"][0]["dependencies"][0]["rename"] = json!("renamed");
    process(&h, meta, false);
    let mut msg = remove();
    msg["key"] = json!("renamed");
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, msg).unwrap();
    assert!(apply(&h, &mut p, &plan).unwrap()["error"].is_null());
    let text = read(&h, ROOT);
    assert!(!text.contains("renamed"));
    assert!(text.contains("sample='2'") && text.contains("other='3'"));
    assert!(workspace::parse(&text).unwrap().contains_key("workspace"));
}
#[test]
fn direct_upgrade_keeps_pin_policy() {
    for (req, expected) in [
        ("^1", "sample@2.0.0"),
        ("=1.0.0", "sample@=2.0.0"),
        ("~1.2", "sample@~2.0.0"),
    ] {
        let h = fixture();
        h.add_file("a/Cargo.toml", &format!("[dependencies]\nsample='{req}'"));
        let mut m = metadata();
        m["packages"][0]["dependencies"][0]["req"] = json!(req);
        process(&h, m, false);
        preview(&h,&mut Panel::default(),json!({"action":"upgrade","name":"sample","version":"2.0.0","kind":"normal","members":["a"]})).unwrap();
        assert_eq!(
            h.process_runs().last().unwrap().args,
            ["add", expected, "-p", "a", "--dry-run"]
        );
    }
}
#[test]
fn shared_install_failure_restores_root_and_member() {
    let h = fixture();
    process(&h, metadata(), true);
    let mut p = Panel::default();
    let plan=preview(&h,&mut p,json!({"action":"add","name":"another","version":"2.0.0","destination":"workspace","kind":"dev","members":["a"],"defaults":false,"features":["serde"]})).unwrap();
    assert_eq!(plan["files"], json!({"Cargo.toml":"","a/Cargo.toml":"a"}));
    assert_eq!(
        apply(&h, &mut p, &plan).unwrap()["error"],
        "resolution failed"
    );
    assert_eq!(read(&h, ROOT), ROOT_TEXT);
    assert_eq!(read(&h, "a/Cargo.toml"), A);
}

#[test]
fn cached_details_refresh_only_versions() {
    let h = fixture();
    h.on_fetch(|req| {
        assert_eq!(req.url, "https://crates.io/api/v1/crates/sample/versions");
        Ok(HttpResponse {
            status: 200,
            body: br#"{"versions":[{"num":"2","yanked":true},{"num":"1","yanked":false,"features":{"std":[]},"created_at":"2026-12-07T06:04:29Z"}]}"#.to_vec(),
            ..Default::default()
        })
    });
    let result = call(
        &h,
        &mut Panel::default(),
        json!({"op":"details","name":"sample","versionsOnly":true}),
    )
    .unwrap();
    assert_eq!(
        result["details"],
        json!({"name":"sample","versions":[{"version":"1","license":null,"features":["std"],"defaults":[],"publishedAt":"2026-12-07T06:04:29Z","downloads":null}]})
    );
}

#[test]
fn registry_filters_encode_one_parameter() {
    for (message, encoded) in [
        (json!({"op":"search","query":"moon"}), "q=moon"),
        (
            json!({"op":"search","query":"","keywords":["c++"]}),
            "keyword=c%2B%2B",
        ),
        (
            json!({"op":"search","query":"","categories":["development-tools::cargo-plugins"]}),
            "category=development-tools%3A%3Acargo-plugins",
        ),
    ] {
        let h = fixture();
        h.on_fetch(move |req| {
            assert_eq!(
                req.url,
                format!("https://crates.io/api/v1/crates?per_page=25&{encoded}")
            );
            Ok(HttpResponse {
                status: 200,
                body: br#"{"crates":[]}"#.to_vec(),
                ..Default::default()
            })
        });
        call(&h, &mut Panel::default(), message).unwrap();
    }
}

#[test]
fn details_expose_category_slugs() {
    let h = fixture();
    h.on_fetch(|_| {
        Ok(HttpResponse {
            status: 200,
            body: br#"{"crate":{"categories":["embedded"]},"versions":[]}"#.to_vec(),
            ..Default::default()
        })
    });
    assert_eq!(
        registry::details("sample", false).unwrap()["details"]["categories"],
        json!(["embedded"])
    );
}

#[test]
fn search_only_returns_crates_with_usable_versions() {
    let h = fixture();
    h.on_fetch(|_| {
        let body = json!({"crates":[
            {"id":"pavia-contract-derive","yanked":true,"max_version":"0.0.0","max_stable_version":null},
            {"id":"empty","num_versions":0,"max_version":"0.0.0"},
            {"id":"missing","max_version":null},
            {"id":"invalid","max_version":"unknown"},
            {"id":"zero","yanked":false,"max_version":"0.0.0"},
            {"id":"preview","max_stable_version":null,"max_version":"1.0.0-rc.1"},
            {"id":"stable","max_stable_version":"1.2.3","max_version":"2.0.0-beta.1"}
        ]});
        Ok(HttpResponse {
            status: 200,
            body: body.to_string().into_bytes(),
            ..Default::default()
        })
    });
    let response = call(&h, &mut Panel::default(), json!({"op":"search","query":""})).unwrap();
    assert_eq!(
        response["results"],
        json!([
            {"name":"zero","version":"0.0.0","description":null},
            {"name":"preview","version":"1.0.0-rc.1","description":null},
            {"name":"stable","version":"1.2.3","description":null}
        ])
    );
}

#[test]
fn combined_registry_search_intersects_each_category_with_previous_matches() {
    let h = fixture();
    h.on_fetch(|req| {
        let ids = match req
            .url
            .strip_prefix("https://crates.io/api/v1/crates?per_page=25&")
            .unwrap()
        {
            "q=embassy+time&all_keywords=async+c%2B%2B&category=embedded" => vec!["a", "b", "c"],
            "category=no-std&ids%5B%5D=a&ids%5B%5D=b&ids%5B%5D=c" => vec!["c", "b"],
            "category=hardware-support&ids%5B%5D=b&ids%5B%5D=c" => vec!["c"],
            other => panic!("unexpected search: {other}"),
        };
        let crates = ids
            .iter()
            .map(|id| json!({"id":id,"max_version":"1.0.0"}))
            .collect::<Vec<_>>();
        Ok(HttpResponse {
            status: 200,
            body: json!({"crates":crates}).to_string().into_bytes(),
            ..Default::default()
        })
    });
    let response = call(&h,&mut Panel::default(),json!({"op":"search","query":"embassy time","keywords":["async","c++"],"categories":["embedded","no-std","hardware-support"]})).unwrap();
    assert_eq!(
        response["results"],
        json!([{"name":"c","description":null,"version":"1.0.0"}])
    );
}

#[test]
fn search_cursor_keeps_filters_and_ignores_other_next_page_parameters() {
    let h = fixture();
    h.on_fetch(|req| {
        let body = match req.url.as_str() {
            "https://crates.io/api/v1/crates?per_page=25&q=moon&keyword=cli&category=embedded" =>
                json!({"crates":[{"id":"moon"}],"meta":{"next_page":"?q=other&seek=abc%2B123%3D&per_page=100"}}),
            "https://crates.io/api/v1/crates?per_page=25&q=moon&keyword=cli&category=embedded&seek=abc%2B123%3D" =>
                json!({"crates":[{"id":"moon2","max_version":"1.0.0"}],"meta":{"next_page":null}}),
            other => panic!("unexpected URL {other}"),
        };
        Ok(HttpResponse {status:200,body:body.to_string().into_bytes(),..Default::default()})
    });
    let mut panel = Panel::default();
    let mut msg =
        json!({"op":"search","query":"moon","keywords":["cli"],"categories":["embedded"]});
    let first = call(&h, &mut panel, msg.clone()).unwrap();
    assert_eq!(first["results"], json!([]));
    assert_eq!(first["nextCursor"], "abc+123=");
    msg["cursor"] = first["nextCursor"].clone();
    let last = call(&h, &mut panel, msg).unwrap();
    assert_eq!(last["results"][0]["name"], "moon2");
    assert!(last["nextCursor"].is_null());
}

#[test]
fn details_separate_total_and_version_downloads() {
    let h = fixture();
    h.on_fetch(|_|Ok(HttpResponse{status:200,body:br#"{"crate":{"downloads":200},"versions":[{"num":"1","yanked":false,"features":{},"downloads":0}]}"#.to_vec(),..Default::default()}));
    let d = &registry::details("sample", false).unwrap()["details"];
    assert_eq!(d["downloads"], 200);
    assert_eq!(d["versions"][0]["downloads"], 0);
}

#[test]
fn attribution_keeps_only_names_and_scopes_them_to_the_package() {
    let h = fixture();
    let mut meta = metadata();
    meta["packages"][0]["authors"] = json!([
        " Alice <alice@example.org> ",
        "Bob",
        "Bob",
        "anon@example.org",
        "<other@example.org>"
    ]);
    meta["packages"].as_array_mut().unwrap().push(json!({"id":"remote","name":"a","version":"0.1.0","manifest_path":"/outside/Cargo.toml","dependencies":[],"source":REG,"authors":["Team"]}));
    process(&h, meta, false);
    let result = call(&h, &mut Panel::default(), json!({"op":"workspace"})).unwrap();
    assert_eq!(
        result["authors"],
        json!({"local:a@0.1.0":["Alice","Bob"],"registry:a@0.1.0":["Team"]})
    );
}

#[test]
fn publisher_is_version_specific_and_survives_cache_refresh() {
    let h = fixture();
    h.on_fetch(|_| Ok(HttpResponse{status:200,body:json!({"crate":{},"versions":[
        {"num":"3","features":{},"yanked":false,"published_by":{"name":"Alice","login":"alice-dev"}},
        {"num":"2","features":{},"yanked":false,"published_by":{"name":"alice@example.org","login":"bot"}},
        {"num":"1","features":{},"yanked":false,"published_by":null}]}).to_string().into_bytes(),..Default::default()}));
    for refresh in [false, true] {
        let result = registry::details("sample", refresh).unwrap();
        let versions = &result["details"]["versions"];
        assert_eq!(versions[0]["publishedBy"], "Alice (@alice-dev)");
        assert_eq!(versions[1]["publishedBy"], "@bot");
        assert!(versions[2].get("publishedBy").is_none());
    }
}

#[test]
fn cooldown_filters_recent_releases_and_guards_batch() {
    let h = fixture();
    h.set_setting("releasePolicy", r#""date""#);
    h.set_setting("releaseDate", r#""2026-02-28""#);
    h.on_fetch(|req| {
        let body=if req.url.contains('?'){
            json!({"crates":[{"id":"sample","max_stable_version":"2.0.0","updated_at":"2026-03-01T00:00:00Z"},{"id":"old","max_version":"1.0.0","updated_at":"2025-12-01T00:00:00Z"}]})
        } else {
            json!({"versions":[
                {"num":"2.0.0","yanked":false,"features":{},"created_at":"2026-03-01T00:00:00Z"},
                {"num":"1.1.0","yanked":true,"created_at":"2025-01-01T00:00:00Z"},
                {"num":"1.0.0","yanked":false,"features":{},"created_at":"2026-02-28T23:59:59.999999Z"},
                {"num":"1.2.0","yanked":false,"features":{}}
            ]})
        };
        Ok(HttpResponse{status:200,body:body.to_string().into_bytes(),..Default::default()})
    });
    let mut p = Panel::default();
    assert_eq!(
        call(&h, &mut p, json!({"op":"workspace"})).unwrap()["cooldown"],
        "Through 2026-02-28 UTC"
    );
    let search = call(&h, &mut p, json!({"op":"search","query":""})).unwrap();
    assert_eq!(search["results"][0]["checkDate"], true);
    assert!(search["results"][1]["checkDate"].is_null());
    let updates = call(&h, &mut p, json!({"op":"updates"})).unwrap();
    assert_eq!(updates["updates"][0]["checkDate"], true);
    let found = call(
        &h,
        &mut p,
        json!({"op":"eligible","name":"sample","current":["1.0.0-beta.1","1.0.0","2.0.0"]}),
    )
    .unwrap();
    assert_eq!(found["eligible"]["version"], "1.0.0");
    assert_eq!(found["eligible"]["newerThan"], json!(["1.0.0-beta.1"]));
    let details = registry::details("sample", true).unwrap();
    let versions = &details["details"]["versions"];
    assert_eq!(versions[0]["excluded"], true);
    assert!(versions[1]["excluded"].is_null());
    assert_eq!(versions[2]["excluded"], true);
    assert!(
        call(&h, &mut p, json!({"op":"preview","action":"updateAll"}))
            .unwrap_err()
            .contains("cooldown")
    );
    h.set_setting("releaseDate", r#""2026-02-29""#);
    assert!(
        registry::details("sample", true)
            .unwrap_err()
            .contains("YYYY-MM-DD")
    );
}

#[test]
fn rolling_cooldown_uses_full_days_and_fails_closed() {
    let h = fixture();
    h.set_setting("releasePolicy", r#""days""#);
    h.set_setting("releaseDays", "7");
    let now = "2026-03-05T12:00:00Z".parse().unwrap();
    let cutoff = Cooldown::at(now).unwrap().unwrap();
    assert!(cutoff.allows(&json!("2026-02-26T12:00:00Z")));
    assert!(!cutoff.allows(&json!("2026-02-26T12:00:00.001Z")));
    assert!(!cutoff.allows(&Value::Null));
    h.set_setting("releaseDays", "0");
    assert!(Cooldown::at(now).is_err());
}

#[test]
fn enabling_cooldown_invalidates_a_pending_batch() {
    let h = fixture();
    let mut p = Panel::default();
    let plan = preview(
        &h,
        &mut p,
        json!({"action":"updateAll","scope":":workspace","specs":["sample@1.0.0-beta.1"]}),
    )
    .unwrap();
    h.set_setting("releasePolicy", r#""days""#);
    assert!(apply(&h, &mut p, &plan).unwrap_err().contains("cooldown"));
    assert_eq!(
        h.process_runs().last().unwrap().args.last().unwrap(),
        "--dry-run"
    );
}

#[test]
fn update_dates_use_locked_release_even_if_yanked() {
    let h = fixture();
    h.on_fetch(|_| {
        Ok(HttpResponse {
            status: 200,
            body: json!({"versions":[
                {"num":"1.0.0","created_at":"2020-01-01T00:00:00Z","yanked":true},
                {"num":"2.0.0","created_at":"2025-01-01T00:00:00Z","yanked":false}
            ]})
            .to_string()
            .into_bytes(),
            ..Default::default()
        })
    });
    let result = call(
        &h,
        &mut Panel::default(),
        json!({"op":"eligible","name":"sample","current":["1.0.0"]}),
    )
    .unwrap();
    assert_eq!(
        result["eligible"]["dates"],
        json!({"1.0.0":"2020-01-01T00:00:00Z"})
    );
}

#[test]
fn local_audit_handles_findings_and_missing_tools() {
    let h = fixture();
    let mut p = Panel::default();
    assert!(call(&h, &mut p, json!({"op":"workspace"})).unwrap()["audit"].is_null());
    h.on_process("cargo",|args,stdin|{
        if args[0]=="metadata" {
            return Ok(ProcessOutput{status:Some(0),stdout:metadata().to_string(),stderr:String::new()});
        }
        assert_eq!(args,["audit","--no-fetch","--no-yanked","--json","--file","-"]);
        assert!(stdin.unwrap().contains("sample"));
        let findings=json!({"vulnerabilities":{"count":2,"list":[
           {"package":{"name":"sample","version":"1.0.0-beta.1","source":REG},"advisory":{"id":"RUSTSEC-2020-0001","title":"Example"}},
           {"package":{"name":"other","version":"2.0.0","source":"git+https://example.org"},"advisory":{"id":"RUSTSEC-2020-0002","title":"Other"}}
        ]}});
        Ok(ProcessOutput{status:Some(1),stdout:findings.to_string(),stderr:String::new()})
    });
    assert_eq!(
        call(&h, &mut p, json!({"op":"workspace"})).unwrap()["audit"],
        json!({"sample@1.0.0-beta.1":["RUSTSEC-2020-0001 · Example"]})
    );
}

#[test]
fn compatible_versions() {
    let cases: Vec<(String, String, bool)> =
        serde_json::from_str(include_str!("tests/version-lines.json")).unwrap();
    for (a, b, same) in cases {
        let parse = |v: &str| semver::Version::parse(v).unwrap();
        assert_eq!(
            workspace::same_line(&parse(&a), &parse(&b)),
            same,
            "{a} {b}"
        );
    }
}

#[test]
fn member_update_past_the_requirement() {
    let update = |kind: &str| json!({"action":"update","name":"sample","version":"2.0.0","kind":kind,"members":["a"]});
    let shared = fixture();
    // Refused, with the flag the page needs to ask for the workspace change.
    let reply = preview(&shared, &mut Panel::default(), update("normal")).unwrap();
    assert_eq!(
        reply,
        json!({"error":"Change this shared requirement in the workspace Cargo.toml.","sharedRequirement":true})
    );
    drop(shared);

    let with = |manifest: &str, field: &str, value: &str| {
        let h = fixture();
        h.add_file("a/Cargo.toml", manifest);
        let mut m = metadata();
        m["packages"][0]["dependencies"][0][field] = json!(value);
        process(&h, m, false);
        h
    };
    for (manifest, field, value, expected) in [
        (
            "[dependencies]\ns={package='sample',version='1'}\n",
            "rename",
            "s",
            "Cannot replace a path, Git or renamed dependency",
        ),
        (
            "[target.'cfg(unix)'.dependencies]\nsample='1'\n",
            "target",
            "cfg(unix)",
            "Edit target-specific dependencies in Cargo.toml",
        ),
    ] {
        let h = with(manifest, field, value);
        let err = preview(&h, &mut Panel::default(), update("normal")).unwrap_err();
        assert_eq!(err, expected);
    }

    let mut f = Fixture::with_fake_cargo(with("[dev-dependencies]\nsample='1'\n", "kind", "dev"));
    let plan = preview(&f.host, &mut f.panel, update("dev")).unwrap();
    assert_eq!(
        f.host.process_runs().last().unwrap().args,
        ["add", "sample@2.0.0", "--dev", "-p", "a", "--dry-run"]
    );
    assert!(
        plan["preview"]
            .as_str()
            .unwrap()
            .ends_with("$ cargo update -p sample --precise 2.0.0")
    );
    // The fake Cargo resolves nothing, so the chosen version is not locked.
    assert_eq!(
        apply(&f.host, &mut f.panel, &plan).unwrap()["error"],
        "Cargo locked no sample version compatible with 2.0.0."
    );
}

#[test]
fn a_failed_change_that_was_restored_says_every_file_is_as_before() {
    let h = fixture();
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    process(&h, metadata(), true);
    let result = apply(&h, &mut p, &plan).unwrap();
    assert!(!result["error"].is_null(), "{result}");
    assert_eq!(result["diff"], "Every file is as it was before the change.");
}
