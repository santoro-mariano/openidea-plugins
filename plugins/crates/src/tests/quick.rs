//! Which changes may skip the review dialog, and who else a change moves.
use super::*;

/// What a member says about `sample`, and the versions it has installed.
type Entry = Option<(&'static str, &'static [&'static str])>;
const SHARED: &str = "shared";

#[derive(Default, Clone, Copy)]
struct World {
    /// The requirement in `[workspace.dependencies]`, empty when there is none.
    root: &'static str,
    a: Entry,
    b: Entry,
    /// Versions of `sample` that only a dependency of `a` uses.
    deeper: &'static [&'static str],
    no_lock: bool,
}

impl World {
    fn build(self) -> MockHost {
        let h = MockHost::install().with_capabilities(&[
            "project.read",
            "process:cargo",
            "project.write",
        ]);
        h.set_project_root(Some("/project"));
        let mut root = "[workspace]\nmembers = ['a', 'b']\n[workspace.dependencies]\n".to_owned();
        if !self.root.is_empty() {
            root.push_str(&format!("sample = '{}'\n", self.root));
        }
        h.add_file(ROOT, &root);
        let id = |v: &str| format!("sample@{v}");
        let edges = |versions: &[&str]| -> Vec<Value> {
            versions
                .iter()
                .map(|v| json!({"pkg":id(v),"dep_kinds":[{"kind":null,"target":null}]}))
                .collect()
        };
        let mut versions = BTreeSet::from_iter(self.deeper.iter().copied());
        let mut packages = vec![];
        let mut nodes = vec![];
        for (name, entry) in [("a", self.a), ("b", self.b)] {
            let mut dependencies = vec![];
            let mut manifest = "[dependencies]\n".to_owned();
            let mut deps = vec![];
            if let Some((req, installed)) = entry {
                if req == SHARED {
                    manifest.push_str("sample.workspace = true\n");
                } else {
                    manifest.push_str(&format!("sample = '{req}'\n"));
                }
                let req = if req == SHARED { self.root } else { req };
                dependencies.push(json!({"name":"sample","source":REG,"req":req,"features":[],"optional":false,"uses_default_features":true}));
                deps = edges(installed);
                versions.extend(installed.iter().copied());
            }
            if name == "a" && !self.deeper.is_empty() {
                deps.push(json!({"pkg":"util","dep_kinds":[{"kind":null,"target":null}]}));
            }
            h.add_file(&format!("{name}/Cargo.toml"), &manifest);
            packages.push(json!({"id":name,"name":name,"version":"0.1.0","manifest_path":format!("/project/{name}/Cargo.toml"),"dependencies":dependencies}));
            nodes.push(json!({"id":name,"deps":deps}));
        }
        let mut lock = String::new();
        for v in &versions {
            lock.push_str(&format!(
                "[[package]]\nname='sample'\nversion='{v}'\nsource='{REG}'\n"
            ));
            packages.push(json!({"id":id(v),"name":"sample","version":v,"manifest_path":"/registry/Cargo.toml","source":REG,"dependencies":[]}));
            nodes.push(json!({"id":id(v),"deps":[]}));
        }
        if !self.deeper.is_empty() {
            packages.push(json!({"id":"util","name":"util","version":"1.0.0","manifest_path":"/registry/util/Cargo.toml","source":REG,"dependencies":[]}));
            nodes.push(json!({"id":"util","deps":edges(self.deeper)}));
        }
        if !self.no_lock {
            h.add_file(LOCK, &lock);
        }
        process(
            &h,
            json!({"workspace_root":"/project","workspace_members":["a","b"],"packages":packages,"resolve":{"nodes":nodes}}),
            false,
        );
        h
    }
}

/// The dependency of `a`, in Cargo.lock, and its line for `sample`.
fn util(line: &str) -> String {
    format!("[[package]]\nname='util'\nversion='1.0.0'\nsource='{REG}'\ndependencies=['{line}']\n")
}

fn change(action: &str, members: &[&str], version: &str) -> Value {
    json!({"action":action,"name":"sample","kind":"normal","members":members,"version":version})
}
fn shared(version: &str) -> Value {
    json!({"action":"update","destination":"root","name":"sample","kind":"normal","members":[],"version":version})
}
fn inherit(version: &str) -> Value {
    json!({"action":"add","destination":"workspace","name":"sample","kind":"normal","members":["b"],"version":version})
}

/// Every action, on a workspace where it may skip the review and where not.
fn cases() -> Vec<(&'static str, World, Value, bool)> {
    let shared_one = World {
        root: "1",
        a: Some((SHARED, &["1.1.0"])),
        ..World::default()
    };
    let direct = World {
        a: Some(("^1", &["1.1.0"])),
        ..World::default()
    };
    let two = World {
        a: Some(("^1", &["1.0.0", "1.1.0"])),
        ..World::default()
    };
    let locked_newer = World {
        a: Some(("^1", &["1.2.0"])),
        ..World::default()
    };
    let with = |req: &'static str| World {
        a: Some((req, &["1.1.0"])),
        ..World::default()
    };
    let no_lock = World {
        no_lock: true,
        ..direct
    };
    let unused = World {
        root: "1",
        ..World::default()
    };
    let shares = |root: &'static str, b: Entry| World {
        root,
        a: Some((SHARED, &["1.0.0"])),
        b,
        ..World::default()
    };
    let also: Entry = Some((SHARED, &["1.0.0"]));
    let mut other_key = inherit("1.2.0");
    other_key["key"] = json!("other");
    vec![
        ("shared compatible", shared_one, shared("1.2.0"), true),
        ("shared breaking", shared_one, shared("2.0.0"), false),
        ("shared older", shared_one, shared("1.0.0"), false),
        (
            "exact pin of two members",
            shares("=1.0.0", also),
            shared("1.1.0"),
            false,
        ),
        (
            "tilde pin of two members",
            shares("~1.0", also),
            shared("1.1.0"),
            false,
        ),
        (
            "exact pin of one member",
            shares("=1.0.0", None),
            shared("1.1.0"),
            true,
        ),
        (
            "tilde pin of one member",
            shares("~1.0", None),
            shared("1.1.0"),
            true,
        ),
        (
            "tilde pin that admits the version",
            shares("~1", also),
            shared("1.1.0"),
            true,
        ),
        (
            "plain requirement of two members",
            shares("1.0", also),
            shared("1.1.0"),
            true,
        ),
        (
            "a member's own exact pin",
            with("=1.1.0"),
            change("upgrade", &["a"], "1.2.0"),
            true,
        ),
        (
            "a member's own tilde pin",
            with("~1.1"),
            change("upgrade", &["a"], "1.2.0"),
            true,
        ),
        ("update", direct, change("update", &["a"], "1.2.0"), true),
        ("upgrade", direct, change("upgrade", &["a"], "1.2.0"), true),
        (
            "breaking",
            direct,
            change("upgrade", &["a"], "2.0.0"),
            false,
        ),
        ("older", direct, change("update", &["a"], "1.0.0"), false),
        (
            "two installed",
            two,
            change("update", &["a"], "1.2.0"),
            false,
        ),
        (
            "pre-release",
            direct,
            change("upgrade", &["a"], "1.2.0-beta.1"),
            false,
        ),
        (
            "no lockfile",
            no_lock,
            change("upgrade", &["a"], "1.2.0"),
            false,
        ),
        (
            "comma",
            with(">=1, <2"),
            change("upgrade", &["a"], "1.2.0"),
            false,
        ),
        (
            "wildcard",
            with("1.*"),
            change("upgrade", &["a"], "1.2.0"),
            false,
        ),
        (
            "add onto, compatible",
            direct,
            change("add", &["a"], "1.2.0"),
            true,
        ),
        (
            "add onto, breaking",
            direct,
            change("add", &["a"], "2.0.0"),
            false,
        ),
        (
            "add onto, older",
            direct,
            change("add", &["a"], "1.0.0"),
            false,
        ),
        (
            "add below the lock",
            locked_newer,
            change("add", &["b"], "1.1.0"),
            false,
        ),
        (
            "add the locked one",
            locked_newer,
            change("add", &["b"], "1.2.0"),
            true,
        ),
        (
            "add another line",
            locked_newer,
            change("add", &["b"], "2.0.0"),
            true,
        ),
        ("inherit", shared_one, inherit("1.2.0"), true),
        (
            "inherit, several lines",
            World {
                root: "0",
                a: Some((SHARED, &["0.8.0"])),
                ..World::default()
            },
            inherit("0.8.0"),
            false,
        ),
        (
            "inherit, one 0.x line",
            World {
                root: "0.8",
                a: Some((SHARED, &["0.8.0"])),
                ..World::default()
            },
            inherit("0.8.0"),
            true,
        ),
        (
            "inherit, nothing installed",
            unused,
            inherit("1.2.0"),
            false,
        ),
        ("features", direct, change("add", &["a"], ""), true),
        (
            "features, comma",
            with(">=1, <2"),
            change("add", &["a"], ""),
            false,
        ),
        (
            "features of two, one comma",
            World {
                b: Some((">=1, <2", &["1.1.0"])),
                ..direct
            },
            change("add", &["a", "b"], ""),
            false,
        ),
        (
            "install directly, the locked one",
            shared_one,
            change("add", &["b"], "1.1.0"),
            true,
        ),
        (
            "install directly, newer",
            shared_one,
            change("add", &["b"], "1.2.0"),
            false,
        ),
        (
            "install directly, older",
            shared_one,
            change("add", &["b"], "1.0.0"),
            false,
        ),
        (
            "install directly, pre-release",
            shared_one,
            change("add", &["b"], "1.2.0-beta.1"),
            false,
        ),
        (
            "install directly, another line",
            shared_one,
            change("add", &["b"], "2.0.0"),
            true,
        ),
        ("inherit, another key", unused, other_key, false),
        ("removal", direct, change("remove", &["a"], ""), false),
        (
            "membership",
            shared_one,
            json!({"action":"membership","key":"sample","name":"sample","changes":{"b":true}}),
            false,
        ),
        (
            "update all",
            direct,
            json!({"action":"updateAll","scope":"a","specs":["sample@1.1.0"]}),
            false,
        ),
    ]
}

/// Only an install names a version, so without one the entry has to be there.
#[test]
fn an_add_without_a_version_needs_the_entry() {
    let direct = World {
        a: Some(("^1", &["1.1.0"])),
        ..World::default()
    };
    for members in [&["b"][..], &["a", "b"]] {
        let refused = preview(
            &direct.build(),
            &mut Panel::default(),
            change("add", members, ""),
        );
        assert_eq!(
            refused.unwrap_err(),
            "b no longer has sample in [dependencies]. Refresh and try again.",
            "{members:?}"
        );
    }
}

#[test]
fn a_patch_of_the_crate_opens_the_review() {
    let shared_one = World {
        root: "1",
        a: Some((SHARED, &["1.1.0"])),
        ..World::default()
    };
    let update = || change("upgrade", &["a"], "1.2.0");
    let declare = json!({"action":"add","destination":"root","name":"sample","kind":"normal","members":[],"version":"1.2.0"});
    let inline = "[patch.crates-io]\nsample = { path = '../sample' }\n";
    let unused = "[[patch.unused]]\nname = 'sample'\nversion = '1.2.0'\n";
    for (case, root, lock, msg, expected) in [
        ("no patch", "", "", update(), true),
        ("inline", inline, "", update(), false),
        (
            "a table",
            "[patch.crates-io.sample]\npath = '../sample'\n",
            "",
            update(),
            false,
        ),
        (
            "dotted keys",
            "[patch]\ncrates-io.sample.path = '../sample'\n",
            "",
            update(),
            false,
        ),
        (
            "an inline source",
            "[patch]\ncrates-io = { sample = { path = '../sample' } }\n",
            "",
            update(),
            false,
        ),
        (
            "the registry's address",
            "[patch.'https://github.com/rust-lang/crates.io-index']\nsample = { path = '../sample' }\n",
            "",
            update(),
            false,
        ),
        (
            "another key",
            "[patch.crates-io]\nmine = { package = 'sample', path = '../sample' }\n",
            "",
            update(),
            false,
        ),
        (
            "the second table",
            "[patch.'https://example.org/index']\nother = { path = '../other' }\n[patch.crates-io]\nsample = { path = '../sample' }\n",
            "",
            update(),
            false,
        ),
        ("only in Cargo.lock", "", unused, update(), false),
        ("inherit", inline, "", inherit("1.1.0"), false),
        ("install", inline, "", change("add", &["b"], "1.1.0"), false),
        // What follows changes nothing that a patch could replace.
        (
            "another crate",
            "[patch.crates-io]\nsample_utils = { path = '../utils' }\n",
            "[[patch.unused]]\nname = 'sample_utils'\nversion = '1.2.0'\n",
            update(),
            true,
        ),
        ("features", inline, "", change("add", &["a"], ""), true),
        ("declare", inline, "", declare, true),
    ] {
        let world = match case {
            "declare" => World::default(),
            _ => shared_one,
        };
        let h = world.build();
        h.add_file(ROOT, &(read(&h, ROOT) + root));
        h.add_file(LOCK, &(read(&h, LOCK) + lock));
        assert_eq!(quick(&h, msg), expected, "{case}");
    }
}

#[test]
fn a_requirement_admits_one_line_or_more() {
    let max = format!("={}.0.0", u64::MAX);
    for (requirement, version, expected) in [
        ("1.0", "1.0.0", true),
        ("^1", "1.0.0", true),
        ("=1.0.0", "1.0.0", true),
        ("~1.2", "1.2.0", true),
        ("1.*", "1.0.0", true),
        (">=1.0, <2", "1.0.0", true),
        (">=1, <1.3", "1.0.0", true),
        ("0.3", "0.3.0", true),
        (">=0.3, <0.4", "0.3.0", true),
        ("^0.0.3", "0.0.3", true),
        ("=0.0.0", "0.0.0", true),
        ("0", "0.3.0", false),
        ("0.0", "0.0.3", false),
        ("0.*", "0.3.0", false),
        ("~0", "0.3.0", false),
        (">=0.3, <0.5", "0.3.0", false),
        // It admits 0.0.4, which is another line.
        ("~0.0.3", "0.0.3", false),
        ("*", "1.0.0", false),
        ("<2", "1.0.0", false),
        (">1.0", "1.1.0", false),
        (">=1", "1.0.0", false),
        (">=1, <=2", "1.0.0", false),
        (">=1, <3", "1.0.0", false),
        (">=1, <3", "2.0.0", false),
        ("<=0.0.3", "0.0.3", false),
        ("<=0.3", "0.3.0", false),
        (">=1.0.0-rc.1, <2", "1.0.0", false),
        ("1.0.0-rc.1", "1.0.0", true),
        ("one", "1.0.0", false),
        ("^1", "2.0.0", false),
        ("^1", "3.0.0", false),
        (max.as_str(), &max[1..], false),
    ] {
        let version = version.parse().unwrap();
        let found = workspace::on_one_line(requirement, &version);
        assert_eq!(found, expected, "{requirement} at {version}");
    }
}

fn quick(h: &MockHost, msg: Value) -> Value {
    preview(h, &mut Panel::default(), msg).unwrap()["quick"].clone()
}

#[test]
fn only_safe_changes_skip_the_review() {
    let wrong: Vec<_> = cases()
        .into_iter()
        .filter(|(_, world, msg, expected)| quick(&world.build(), msg.clone()) != *expected)
        .map(|(case, ..)| case)
        .collect();
    assert_eq!(wrong, [""; 0]);
}

#[test]
fn a_change_names_the_members_it_moves() {
    let older = World {
        a: Some(("^1", &["1.0.0"])),
        ..World::default()
    };
    let level = World {
        a: Some(("^1", &["1.1.0"])),
        ..World::default()
    };
    let beside = World {
        root: "1",
        a: Some((SHARED, &["1.1.0"])),
        ..World::default()
    };
    let both_shared = World {
        root: "1",
        a: Some((SHARED, &["1.0.0"])),
        b: Some((SHARED, &["1.0.0"])),
        ..World::default()
    };
    let both = World {
        a: Some(("^1", &["1.0.0"])),
        b: Some(("^1", &["1.0.0"])),
        ..World::default()
    };
    let deeper = World {
        deeper: &["1.0.0"],
        ..older
    };
    for (world, msg, expected_quick, moves) in [
        (
            older,
            change("add", &["b"], "1.1.0"),
            false,
            "Also moves sample to 1.1.0 in a.",
        ),
        (level, change("add", &["b"], "1.1.0"), true, ""),
        (
            beside,
            change("add", &["b"], "1.2.0"),
            false,
            "Also moves sample to 1.2.0 in a.",
        ),
        (
            beside,
            change("add", &["b"], "1.0.0"),
            false,
            "Also moves sample to 1.0.0 in a.",
        ),
        (
            both_shared,
            shared("1.1.0"),
            true,
            "Update Cargo.lock for a, b.",
        ),
        (
            both,
            change("upgrade", &["a"], "1.1.0"),
            true,
            "Also moves sample to 1.1.0 in b.",
        ),
        (
            deeper,
            change("upgrade", &["a"], "1.1.0"),
            true,
            "Dependencies of dependencies move to sample 1.1.0 too.",
        ),
        (
            World {
                deeper: &["1.0.0"],
                ..both
            },
            change("upgrade", &["a"], "1.1.0"),
            true,
            "Also moves sample to 1.1.0 in b. Dependencies of dependencies move to sample 1.1.0 too.",
        ),
        (older, change("upgrade", &["a"], "1.1.0"), true, ""),
    ] {
        let h = world.build();
        // The fake Cargo writes no lockfile, so it has the result already. The
        // versions before the change come from the graph.
        let new = msg["version"].as_str().unwrap();
        let mut lock = read(&h, LOCK);
        if !lock.contains(new) {
            lock.push_str(&format!(
                "[[package]]\nname='sample'\nversion='{new}'\nsource='{REG}'\n"
            ));
        }
        let old = lock.matches("name='sample'").count() > 1;
        let edge = if old {
            format!("sample {new}")
        } else {
            "sample".into()
        };
        for name in ["a", "b"] {
            lock.push_str(&format!(
                "[[package]]\nname='{name}'\nversion='0.1.0'\ndependencies=['{edge}']\n"
            ));
        }
        for version in world.deeper {
            lock.push_str(&util(&format!("sample {version}")));
        }
        h.add_file(LOCK, &lock);
        let mut p = Panel::default();
        let plan = preview(&h, &mut p, msg).unwrap();
        assert_eq!(plan["quick"], expected_quick, "{plan}");
        let summary = plan["summary"].as_str().unwrap();
        assert!(summary.ends_with(moves), "{plan}");
        let reply = apply(&h, &mut p, &plan).unwrap();
        assert!(reply["error"].is_null(), "{reply}");
        // The fake Cargo gives the same versions after the change. When no file
        // changed, nobody looks.
        assert_eq!(reply["moves"], "");
        let looks = reply["unchanged"] == false;
        assert_eq!(loads(&h), 1 + usize::from(looks), "{reply}");
    }
}

#[test]
fn the_graph_decides_before_the_lockfile() {
    let h = World {
        a: Some((">=1, <3", &["2.0.0"])),
        deeper: &["1.0.0"],
        ..World::default()
    }
    .build();
    let mut lock = read(&h, LOCK);
    lock.push_str(
        "[[package]]\nname='a'\nversion='0.1.0'\ndependencies=['sample 1.0.0', 'sample 2.0.0']\n",
    );
    h.add_file(LOCK, &lock);
    let reply = call(&h, &mut Panel::default(), json!({"op":"workspace"})).unwrap();
    assert_eq!(reply["resolved"], true);
    assert_eq!(reply["deps"][0]["version"], "2.0.0");
}

#[test]
fn an_install_the_lockfile_does_not_show_fails() {
    let sample = |v: &str| format!("[[package]]\nname='sample'\nversion='{v}'\nsource='{REG}'\n");
    let b =
        |edges: &str| format!("[[package]]\nname='b'\nversion='0.1.0'\ndependencies=[{edges}]\n");
    let unclear = "Cargo.lock does not show which sample version b uses.";
    for (lock, error) in [
        (sample("1.1.0") + &b("'sample'"), Value::Null),
        (sample("1.1.0") + &b(""), json!(unclear)),
        (sample("1.1.0"), json!(unclear)),
        // An older version of the member's folder is another package.
        (
            sample("1.1.0") + &b("'sample'").replace("0.1.0", "0.2.0"),
            json!(unclear),
        ),
        (
            sample("2.0.0") + &b("'sample'"),
            json!("Cargo locked no sample version compatible with 1.1.0."),
        ),
    ] {
        let h = World::default().build();
        h.add_file(LOCK, &lock);
        let mut p = Panel::default();
        let plan = preview(&h, &mut p, change("add", &["b"], "1.1.0")).unwrap();
        let reply = apply(&h, &mut p, &plan).unwrap();
        assert_eq!(reply["error"], error, "{lock}");
    }
}

#[test]
fn a_workspace_update_says_what_it_writes() {
    let inherits: Entry = Some((SHARED, &["1.0.0"]));
    let own: Entry = Some(("^1", &["1.0.0"]));
    for (root, b, summary) in [
        (
            "~1.0",
            inherits,
            "Change the workspace requirement of sample from ~1.0 to ~1.1.0 and update Cargo.lock for a, b.",
        ),
        ("1.0", inherits, "Update Cargo.lock for a, b."),
        (
            "1.0",
            own,
            "Update Cargo.lock for a. Also moves sample to 1.1.0 in b.",
        ),
    ] {
        let h = World {
            root,
            a: inherits,
            b,
            ..World::default()
        }
        .build();
        let plan = preview(&h, &mut Panel::default(), shared("1.1.0")).unwrap();
        assert_eq!(plan["summary"], summary);
    }
    // Also a member that inherits it for a feature that is off.
    let h = World {
        root: "1.0",
        a: inherits,
        b: Some((SHARED, &[])),
        ..World::default()
    }
    .build();
    let plan = preview(&h, &mut Panel::default(), shared("1.1.0")).unwrap();
    assert_eq!(plan["summary"], "Update Cargo.lock for a, b.");
}

/// `b` has a crate that Cargo.lock names no registry for, and there is no graph.
#[test]
fn an_entry_of_unknown_version_opens_the_review() {
    let lock = format!("[[package]]\nname='sample'\nversion='2.0.0'\nsource='{REG}'\n");
    let patched = lock.replace(REG, "git+https://example.org/sample");
    let member = |name: &str| {
        format!("[[package]]\nname='{name}'\nversion='0.1.0'\ndependencies=['sample']\n")
    };
    let spec = json!({"name":"sample","source":REG,"req":"^2","features":[],"optional":false,"uses_default_features":true});
    let package = |name: &str, dependencies: Value| json!({"id":name,"name":name,"version":"0.1.0","manifest_path":format!("/project/{name}/Cargo.toml"),"dependencies":dependencies});
    for (a, version) in [(json!([spec]), "2.1.0"), (json!([]), "2.0.0")] {
        let h = World::default().build();
        let packages = [package("a", a), package("b", json!([spec]))];
        process(
            &h,
            json!({"workspace_root":"/project","workspace_members":["a","b"],"packages":packages,"resolve":null}),
            false,
        );
        for (sample, known) in [(&lock, true), (&patched, false)] {
            h.add_file(LOCK, &format!("{sample}{}{}", member("a"), member("b")));
            let msg = change("add", &["a"], version);
            assert_eq!(quick(&h, msg), known, "{version} {sample}");
        }
    }
}

/// The declaration decides the version, not the one the request names.
#[test]
fn an_inherited_install_states_no_version() {
    for (installed, quick, picks) in [
        (&["1.1.0"][..], true, ""),
        (
            &[],
            false,
            ". Cargo picks the version and may move other entries of sample.",
        ),
    ] {
        let h = World {
            root: "1",
            a: Some((SHARED, installed)),
            ..World::default()
        }
        .build();
        let plan = preview(&h, &mut Panel::default(), inherit("1.2.0")).unwrap();
        assert_eq!(plan["title"], "Add sample");
        assert_eq!(
            plan["summary"],
            format!("Inherit from workspace in b. Using existing workspace requirement 1{picks}")
        );
        assert_eq!(plan["quick"], quick);
    }
}

#[test]
fn a_declaration_for_nobody_ignores_other_entries() {
    let declare = json!({"action":"add","destination":"root","name":"sample","kind":"normal","members":[],"version":"1.2.0"});
    for (case, b) in [
        ("no other user", None),
        ("another user", Some(("^1", &["1.1.0"][..]))),
        ("an entry of unknown version", Some(("^3", &["1.1.0"][..]))),
    ] {
        let h = World {
            b,
            ..World::default()
        }
        .build();
        let mut p = Panel::default();
        let plan = preview(&h, &mut p, declare.clone()).unwrap();
        assert_eq!(plan["quick"], true, "{case}: {plan}");
        assert_eq!(
            plan["summary"],
            "Declare at the workspace root only. No members will opt in."
        );
        let reply = apply(&h, &mut p, &plan).unwrap();
        assert!(reply["error"].is_null(), "{case}: {reply}");
        assert_eq!(reply["moves"], "", "{case}");
        // Nothing can have moved, so nobody looks.
        assert_eq!(loads(&h), 1, "{case}");
    }
}

#[test]
fn a_git_entry_of_the_same_name_is_not_named() {
    let h = World::default().build();
    let spec = |source: &str| json!([{"name":"sample","source":source,"req":"^1","features":[],"optional":false,"uses_default_features":true}]);
    let package = |name: &str, source: &str| json!({"id":name,"name":name,"version":"0.1.0","manifest_path":format!("/project/{name}/Cargo.toml"),"dependencies":spec(source)});
    let git = "git+https://example.org/sample";
    process(
        &h,
        json!({"workspace_root":"/project","workspace_members":["a","b"],"packages":[package("a", REG),package("b", git)],"resolve":null}),
        false,
    );
    let mut lock = format!(
        "[[package]]\nname='sample'\nversion='1.0.0'\nsource='{REG}'\n[[package]]\nname='sample'\nversion='1.0.0'\nsource='{git}'\n"
    );
    for (name, source) in [("a", REG), ("b", git)] {
        lock.push_str(&format!(
            "[[package]]\nname='{name}'\nversion='0.1.0'\ndependencies=['sample 1.0.0 ({source})']\n"
        ));
    }
    h.add_file(LOCK, &lock);
    let msg = change("upgrade", &["a"], "1.1.0");
    let plan = preview(&h, &mut Panel::default(), msg).unwrap();
    assert_eq!(plan["summary"], "");
    assert_eq!(plan["quick"], true);
}

/// How often the workspace was read.
fn loads(h: &MockHost) -> usize {
    let runs = h.process_runs();
    let graphs = runs
        .iter()
        .filter(|run| run.args[0] == "metadata" && !run.args.iter().any(|a| a == "--no-deps"));
    graphs.count()
}

/// The entries of `sample`: member, key, kind, target and versions.
type Placed = (
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    &'static [&'static str],
);
/// What Cargo says about a workspace with these entries. `deeper` are the
/// versions that a dependency of `a` uses.
fn graph(entries: &[Placed], deeper: &[&str], known: bool) -> Value {
    let id = |v: &str| format!("sample@{v}");
    let package = |id: &str, name: &str, version: &str, path: String, dependencies: Vec<Value>| json!({"id":id,"name":name,"version":version,"manifest_path":path,"source":if path.starts_with("/registry") {json!(REG)} else {Value::Null},"dependencies":dependencies});
    let mut versions = BTreeSet::from_iter(deeper.iter().copied());
    let mut packages = vec![];
    let mut nodes = vec![];
    for name in ["a", "b", "c"] {
        let own = entries.iter().filter(|(member, ..)| *member == name);
        let mut dependencies = vec![];
        let mut deps = vec![];
        for (_, key, kind, target, installed) in own {
            let rename = (*key != "sample").then_some(key);
            dependencies.push(json!({"name":"sample","rename":rename,"source":REG,"req":">=1","kind":kind,"target":target,"features":[],"optional":false,"uses_default_features":true}));
            versions.extend(installed.iter().copied());
            let edges = installed.iter();
            deps.extend(
                edges.map(|v| json!({"pkg":id(v),"dep_kinds":[{"kind":kind,"target":target}]})),
            );
        }
        if name == "a" && !deeper.is_empty() {
            deps.push(json!({"pkg":"util","dep_kinds":[{"kind":null,"target":null}]}));
        }
        let path = format!("/project/{name}/Cargo.toml");
        packages.push(package(name, name, "0.1.0", path, dependencies));
        nodes.push(json!({"id":name,"deps":deps}));
    }
    let registry = || "/registry/Cargo.toml".to_owned();
    for v in versions {
        packages.push(package(&id(v), "sample", v, registry(), vec![]));
        nodes.push(json!({"id":id(v),"deps":[]}));
    }
    if !deeper.is_empty() {
        packages.push(package("util", "util", "1.0.0", registry(), vec![]));
        let edges = deeper.iter();
        let edges: Vec<_> = edges
            .map(|v| json!({"pkg":id(v),"dep_kinds":[{"kind":null,"target":null}]}))
            .collect();
        nodes.push(json!({"id":"util","deps":edges}));
    }
    let resolve = known.then(|| json!({"nodes":nodes}));
    json!({"workspace_root":"/project","workspace_members":["a","b","c"],"packages":packages,"resolve":resolve})
}

/// The preview of giving `c` the crate `sample` 1.1.0 beside a declaration. Cargo
/// says `before` until a command has run and `after` from then on, or fails when
/// there is none. `deeper` is what else Cargo.lock lists.
fn installs(
    before: Value,
    deeper: &str,
    after: impl Fn() -> Option<Value> + 'static,
) -> (MockHost, Panel, Value) {
    let h = World {
        root: "1",
        ..World::default()
    }
    .build();
    h.add_file("c/Cargo.toml", "[dependencies]\n");
    let sample = |v: &str| format!("[[package]]\nname='sample'\nversion='{v}'\nsource='{REG}'\n");
    let c = "[[package]]\nname='c'\nversion='0.1.0'\ndependencies=['sample 1.1.0']\n";
    h.add_file(LOCK, &(sample("1.0.0") + &sample("1.1.0") + c + deeper));
    let ran = std::cell::Cell::new(false);
    h.on_process("cargo", move |args, _| {
        let mut stdout = String::new();
        if args[0] == "metadata" {
            let says = if ran.get() {
                after()
            } else {
                Some(before.clone())
            };
            let full = !args.iter().any(|a| a == "--no-deps");
            match says {
                Some(says) if !full || !says["resolve"].is_null() => stdout = says.to_string(),
                _ => return Err(Error::Failed("offline".into())),
            }
        } else if changes_files(args) {
            ran.set(true);
        }
        Ok(ProcessOutput {
            status: Some(0),
            stdout,
            stderr: String::new(),
        })
    });
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, change("add", &["c"], "1.1.0")).unwrap();
    (h, p, plan)
}
/// Applies that change, and returns what the footer says.
fn moved(before: Value, deeper: &str, after: Option<Value>) -> (MockHost, Panel, Value) {
    let (h, mut p, plan) = installs(before, deeper, move || after.clone());
    let reply = apply(&h, &mut p, &plan).unwrap();
    assert!(reply["error"].is_null(), "{reply}");
    assert_eq!(reply["undo"], "", "{reply}");
    (h, p, reply["moves"].clone())
}
fn changes_files(args: &[String]) -> bool {
    !args.iter().any(|a| a == "--dry-run")
}

#[test]
fn the_footer_says_what_moved() {
    let b = |versions: &'static [&'static str]| ("b", "sample", None, None, versions);
    let a = |versions: &'static [&'static str]| ("a", "sample", None, None, versions);
    let dev = |member: &'static str, versions: &'static [&'static str]| {
        (member, "sample", Some("dev"), None, versions)
    };
    let unix = Some("cfg(unix)");
    let maybe = "Cargo may have moved sample in b.";
    for (case, before, after, expected) in [
        ("stays", vec![b(&["1.0.0"])], vec![b(&["1.0.0"])], ""),
        (
            "moves",
            vec![b(&["1.0.0"])],
            vec![b(&["1.1.0"])],
            "Also moved sample to 1.1.0 in b.",
        ),
        (
            "both stay",
            vec![b(&["1.0.0", "2.0.0"])],
            vec![b(&["1.0.0", "2.0.0"])],
            "",
        ),
        (
            "one other of several",
            vec![b(&["1.0.0", "2.0.0"])],
            vec![b(&["1.1.0"])],
            "Also moved sample to 1.1.0 in b.",
        ),
        (
            "one that was there",
            vec![b(&["1.0.0", "2.0.0"])],
            vec![b(&["2.0.0"])],
            maybe,
        ),
        ("not known before", vec![b(&[])], vec![b(&["1.1.0"])], maybe),
        ("not known after", vec![b(&["1.0.0"])], vec![b(&[])], maybe),
        ("never known", vec![b(&[])], vec![b(&[])], maybe),
        (
            "several after",
            vec![b(&["1.0.0"])],
            vec![b(&["1.1.0", "2.0.0"])],
            maybe,
        ),
        (
            "two members, one version",
            vec![a(&["1.0.0"]), b(&["1.0.0"])],
            vec![a(&["1.1.0"]), b(&["1.1.0"])],
            "Also moved sample to 1.1.0 in a, b.",
        ),
        (
            "two members, two versions",
            vec![a(&["1.0.0"]), b(&["1.0.0"])],
            vec![a(&["2.1.0"]), b(&["1.1.0"])],
            "Also moved sample to 1.1.0 in b. Also moved sample to 2.1.0 in a.",
        ),
        (
            "one moves and one may",
            vec![a(&["1.0.0"]), b(&[])],
            vec![a(&["1.1.0"]), b(&[])],
            "Also moved sample to 1.1.0 in a. Cargo may have moved sample in b.",
        ),
        (
            "one of two sections",
            vec![b(&["1.0.0"]), dev("b", &["2.0.0"])],
            vec![b(&["1.0.0"]), dev("b", &["2.1.0"])],
            "Also moved sample to 2.1.0 in b.",
        ),
        (
            "the other of two sections",
            vec![b(&["1.0.0"]), dev("b", &["2.0.0"])],
            vec![b(&["1.1.0"]), dev("b", &["2.0.0"])],
            "Also moved sample to 1.1.0 in b.",
        ),
        (
            "one of two targets",
            vec![b(&["1.0.0"]), ("b", "sample", None, unix, &["2.0.0"])],
            vec![b(&["1.0.0"]), ("b", "sample", None, unix, &["2.1.0"])],
            "Also moved sample to 2.1.0 in b.",
        ),
        (
            "the other of two targets",
            vec![b(&["1.0.0"]), ("b", "sample", None, unix, &["2.0.0"])],
            vec![b(&["1.1.0"]), ("b", "sample", None, unix, &["2.0.0"])],
            "Also moved sample to 1.1.0 in b.",
        ),
        (
            "another section and another key",
            vec![b(&["1.0.0"]), ("b", "mine", Some("dev"), None, &["2.0.0"])],
            vec![b(&["1.0.0"]), ("b", "mine", Some("dev"), None, &["2.1.0"])],
            "Also moved sample to 2.1.0 in b.",
        ),
        (
            "another section of the member the change is about",
            vec![dev("c", &["1.0.0"])],
            vec![dev("c", &["1.1.0"])],
            "Also moved sample to 1.1.0 in c (dev-dependencies).",
        ),
    ] {
        let (h, _, moves) = moved(
            graph(&before, &[], true),
            "",
            Some(graph(&after, &[], true)),
        );
        assert_eq!(moves, expected, "{case}");
        assert_eq!(loads(&h), 2, "{case}");
    }
}

#[test]
fn the_footer_needs_no_graph_and_no_answer() {
    let entries = [("b", "sample", None, None, &["1.0.0"][..])];
    let before = || graph(&entries, &[], true);
    let (_, _, moves) = moved(before(), "", Some(graph(&entries, &[], false)));
    assert_eq!(moves, "Cargo may have moved sample in b.");

    let (h, mut p, moves) = moved(before(), "", None);
    assert_eq!(moves, "Cargo may have moved sample in other members.");
    let after = read(&h, "c/Cargo.toml");
    assert!(after.contains("sample"), "{after}");
    process(&h, before(), false);
    call(&h, &mut p, json!({"op":"undo"})).unwrap();
    assert_eq!(read(&h, "c/Cargo.toml"), "[dependencies]\n");

    // Nobody else uses the crate.
    let (h, _, moves) = moved(graph(&[], &[], true), "", None);
    assert_eq!(moves, "");
    assert_eq!(loads(&h), 1);
}

/// Every file is back, so nothing moved, also where the versions are not known.
#[test]
fn a_failed_change_reports_no_move() {
    let unknown = || graph(&[("b", "sample", None, None, &[])], &[], true);
    let (h, mut p, plan) = installs(unknown(), "", || None);
    process(&h, unknown(), true);
    let reply = apply(&h, &mut p, &plan).unwrap();
    assert!(!reply["error"].is_null(), "{reply}");
    assert_eq!(reply["moves"], "");
    assert_eq!(loads(&h), 1);
}

/// Cargo can take long to say what moved, and the panel can be closed meanwhile.
#[test]
fn undo_is_there_before_the_footer_is_known() {
    let before = graph(&[("b", "sample", None, None, &["1.0.0"])], &[], true);
    let (h, mut p, plan) = installs(before, "", || panic!("interrupted"));
    assert!(store::load("/project").is_none());
    let run = std::panic::AssertUnwindSafe(|| apply(&h, &mut p, &plan));
    assert!(std::panic::catch_unwind(run).is_err());
    assert!(store::load("/project").is_some());
}

#[test]
fn the_footer_says_when_dependencies_of_dependencies_moved() {
    for (before, after, known, expected) in [
        (&["1.0.0"][..], &["1.0.0"][..], true, ""),
        (
            &["1.0.0"],
            &["1.1.0"],
            true,
            "Dependencies of dependencies moved to another version of sample too.",
        ),
        (
            &["1.0.0"],
            &["1.1.0"],
            false,
            "Dependencies of dependencies may have moved to another version of sample too.",
        ),
        // The review did not say that they move.
        (&["2.0.0"], &["2.0.0"], false, ""),
    ] {
        let after = graph(&[], after, known);
        let mut deeper = util(&format!("sample {}", before[0]));
        if before == ["2.0.0"] {
            deeper += &format!("[[package]]\nname='sample'\nversion='2.0.0'\nsource='{REG}'\n");
        }
        let (_, _, moves) = moved(graph(&[], before, true), &deeper, Some(after));
        assert_eq!(moves, expected, "{before:?} {known}");
    }

    // They use a fork, which is another crate.
    let fork = |version| {
        let mut says = graph(&[], &[version], true);
        for package in says["packages"].as_array_mut().unwrap() {
            if package["name"] == "sample" {
                package["source"] = json!("git+https://example.org/sample");
            }
        }
        says
    };
    let source = "git+https://example.org/sample";
    let deeper = format!("[[package]]\nname='sample'\nversion='1.0.0'\nsource='{source}'\n")
        + &util(&format!("sample 1.0.0 ({source})"));
    let (_, _, moves) = moved(fork("1.0.0"), &deeper, Some(fork("1.1.0")));
    assert_eq!(moves, "");
}

/// Members `a` and `b` with these dependencies, and no dependency graph.
fn members(h: &MockHost, a: Value, b: Value) {
    let package = |name: &str, dependencies: Value| json!({"id":name,"name":name,"version":"0.1.0","manifest_path":format!("/project/{name}/Cargo.toml"),"dependencies":dependencies});
    let packages = [package("a", a), package("b", b)];
    process(
        h,
        json!({"workspace_root":"/project","workspace_members":["a","b"],"packages":packages,"resolve":null}),
        false,
    );
}
/// An entry of `sample` in `[dependencies]`, under another key when one is given.
fn entry(rename: Option<&str>, req: &str, source: &str) -> Value {
    json!({"name":"sample","rename":rename,"source":source,"req":req,"features":[],"optional":false,"uses_default_features":true})
}

/// Only an entry whose version the graph does not give needs Cargo.lock.
#[test]
fn an_unreadable_lockfile_fails_only_where_it_is_needed() {
    for (a, error) in [
        (json!([]), None),
        (json!([entry(None, "^1", REG)]), Some("TOML parse error")),
    ] {
        let h = World::default().build();
        members(&h, a, json!([]));
        h.add_file(LOCK, "<<<<<<< HEAD\nversion = 4\n");
        let reply = call(&h, &mut Panel::default(), json!({"op":"workspace"}));
        match error {
            None => assert_eq!(reply.unwrap()["deps"], json!([])),
            Some(error) => assert!(reply.unwrap_err().starts_with(error)),
        }
    }
}

/// Who uses the crates.io `sample` 1.0.0 among the packages that are no members.
#[test]
fn a_dependency_of_another_crate_uses_the_version_its_line_names() {
    let sample = |v: &str, source: &str| {
        let source = match source {
            "" => String::new(),
            source => format!("source='{source}'\n"),
        };
        format!("[[package]]\nname='sample'\nversion='{v}'\n{source}")
    };
    let one = sample("1.0.0", REG);
    let two = one.clone() + &sample("2.0.0", REG);
    let same = one.clone() + &sample("1.0.0", "");
    let full = format!("sample 1.0.0 ({REG})");
    let used = "a dependency of another crate stays on 1.0.0.";
    for (case, packages, user, line, expected) in [
        ("one package", &one, "util", "sample", true),
        ("several versions", &two, "util", "sample 1.0.0", true),
        ("the other version", &two, "util", "sample 2.0.0", false),
        ("several sources", &same, "util", full.as_str(), true),
        ("the folder", &same, "util", "sample 1.0.0", false),
        ("nothing that is there", &one, "util", "sample 3.0.0", true),
        ("named like a member", &one, "b", "sample", true),
        ("another crate", &one, "util", "other", false),
        ("a longer name", &one, "util", "sample-extra", false),
    ] {
        for source in [REG, ""] {
            // A folder with a member's name and version cannot be there.
            if user == "b" && source.is_empty() {
                continue;
            }
            let h = World::default().build();
            members(&h, json!([entry(None, "^1", REG)]), json!([]));
            let source = match source {
                "" => String::new(),
                source => format!("source='{source}'\n"),
            };
            h.add_file(
                LOCK,
                &format!(
                    "{packages}[[package]]\nname='sample'\nversion='1.1.0'\nsource='git+https://example.org/sample'\n[[package]]\nname='a'\nversion='0.1.0'\ndependencies=['{full}']\n[[package]]\nname='b'\nversion='0.1.0'\n[[package]]\nname='{user}'\nversion='0.1.0'\n{source}dependencies=['{line}']\n"
                ),
            );
            let mut p = Panel::default();
            let deps = call(&h, &mut p, json!({"op":"workspace"})).unwrap()["deps"].clone();
            assert_eq!(deps[0]["version"], "1.0.0", "{case}");
            let plan = preview(&h, &mut p, change("upgrade", &["a"], "1.1.0")).unwrap();
            let summary = plan["summary"].as_str().unwrap();
            assert_eq!(summary.ends_with(used), expected, "{case}: {summary}");
            assert_eq!(plan["quick"], !expected, "{case}");
        }
    }
}

#[test]
fn a_git_entry_gets_no_version_from_crates_io_packages() {
    let h = World::default().build();
    let git = "git+https://example.org/sample";
    let a = [entry(None, "^1", REG), entry(Some("fork"), "*", git)];
    members(&h, json!(a), json!([]));
    h.add_file(
        LOCK,
        &format!(
            "[[package]]\nname='sample'\nversion='1.0.0'\nsource='{REG}'\n[[package]]\nname='sample'\nversion='1.1.0'\nsource='{git}#0123'\n[[package]]\nname='a'\nversion='0.1.0'\ndependencies=['sample 1.0.0', 'sample 1.1.0']\n"
        ),
    );
    let reply = call(&h, &mut Panel::default(), json!({"op":"workspace"})).unwrap();
    let deps = reply["deps"].as_array().unwrap().iter();
    let versions: Vec<_> = deps.map(|d| (&d["key"], &d["version"])).collect();
    assert_eq!(json!(versions), json!([["sample", "1.0.0"], ["fork", ""]]));
}

/// A patch replaces the crates.io package, and Cargo.lock names its own source.
#[test]
fn an_install_can_come_from_a_patch() {
    const GIT: &str = "git+https://example.org/sample?branch=fix";
    let sample = |v: &str, source: &str| {
        let source = match source {
            "" => String::new(),
            GIT => format!("source='{GIT}#0123456789abcdef'\n"),
            _ => format!("source='{source}'\n"),
        };
        format!("[[package]]\nname='sample'\nversion='{v}'\n{source}")
    };
    let member = |name: &str, edge: &str| {
        format!("[[package]]\nname='{name}'\nversion='0.1.0'\ndependencies=['{edge}']\n")
    };
    let mixed = sample("1.1.0", GIT) + &sample("2.1.0", REG);
    let same = sample("1.1.0", GIT) + &sample("1.1.0", REG);
    for (case, lock, error) in [
        (
            "Git",
            sample("1.1.0", GIT) + &member("b", "sample"),
            Value::Null,
        ),
        (
            "a folder",
            sample("1.1.0", "") + &member("b", "sample"),
            Value::Null,
        ),
        (
            "two lines",
            mixed.clone() + &member("b", "sample 1.1.0"),
            Value::Null,
        ),
        (
            "two sources of one version",
            same + &member("b", &format!("sample 1.1.0 ({GIT})")),
            Value::Null,
        ),
        (
            "a folder beside crates.io",
            sample("1.1.0", "") + &sample("1.1.0", REG) + &member("b", "sample 1.1.0"),
            Value::Null,
        ),
        (
            "only another member",
            mixed + &member("a", "sample 1.1.0") + &member("b", "sample 2.1.0"),
            json!("Cargo.lock does not show which sample version b uses."),
        ),
        (
            "a patch nobody uses",
            "[[patch.unused]]\nname='sample'\nversion='1.1.0'\n".into(),
            json!("Cargo locked no sample version compatible with 1.1.0."),
        ),
    ] {
        let h = World::default().build();
        h.add_file(LOCK, &lock);
        let mut p = Panel::default();
        let plan = preview(&h, &mut p, change("add", &["b"], "1.1.0")).unwrap();
        let reply = apply(&h, &mut p, &plan).unwrap();
        assert_eq!(reply["error"], error, "{case}");
    }
}

/// `a` lists 1.1.0 from Git and 2.1.0 from crates.io. The first is a patch,
/// unless `a` names a Git source itself. What `a` requires of another crate says
/// nothing about them.
#[test]
fn a_git_entry_of_the_member_is_not_its_patch() {
    let git = "git+https://example.org/sample";
    let inherited = json!({"name":"sample","source":REG,"req":">=1, <3","features":[],"optional":false,"uses_default_features":true});
    let own = json!({"name":"sample","rename":"own","kind":"dev","source":git,"req":"*","features":[],"optional":false,"uses_default_features":true});
    let another = json!({"name":"early","source":REG,"req":">=1","features":[],"optional":false,"uses_default_features":true});
    for (owner, kept) in [("a", true), ("b", false)] {
        let h = World {
            root: ">=1, <3",
            a: Some((SHARED, &[])),
            ..World::default()
        }
        .build();
        let packages = ["a", "b"].map(|name| {
            let mut dependencies = vec![];
            if name == "a" {
                dependencies.extend([inherited.clone(), another.clone()]);
            }
            if name == owner {
                dependencies.push(own.clone());
            }
            json!({"id":name,"name":name,"version":"0.1.0","manifest_path":format!("/project/{name}/Cargo.toml"),"dependencies":dependencies})
        });
        process(
            &h,
            json!({"workspace_root":"/project","workspace_members":["a","b"],"packages":packages,"resolve":null}),
            false,
        );
        h.add_file(
            LOCK,
            &format!(
                "[[package]]\nname='a'\nversion='0.1.0'\ndependencies=['sample 1.1.0', 'sample 2.1.0']\n[[package]]\nname='sample'\nversion='1.1.0'\nsource='{git}#0123'\n[[package]]\nname='sample'\nversion='2.1.0'\nsource='{REG}'\n"
            ),
        );
        let mut p = Panel::default();
        let plan = preview(&h, &mut p, shared("1.1.0")).unwrap();
        let reply = apply(&h, &mut p, &plan).unwrap();
        let expected = if kept {
            json!("Cargo kept sample 2.1.0 for a, not 1.1.0.")
        } else {
            Value::Null
        };
        assert_eq!(reply["error"], expected, "{owner}");
    }
}

#[test]
fn nothing_is_quick_during_a_cooldown() {
    let policies: [&[(&str, &str)]; 3] = [
        &[("releasePolicy", r#""days""#)],
        &[
            ("releasePolicy", r#""date""#),
            ("releaseDate", r#""2026-01-01""#),
        ],
        &[("releasePolicy", r#""sometimes""#)],
    ];
    for policy in policies {
        for (case, world, msg, safe) in cases() {
            if !safe {
                continue;
            }
            let h = world.build();
            for (key, value) in policy {
                h.set_setting(key, value);
            }
            assert_eq!(quick(&h, msg), false, "{case} {policy:?}");
        }
    }

    // Switched on between the preview and the apply.
    let h = World {
        root: "1",
        a: Some((SHARED, &["1.1.0"])),
        ..World::default()
    }
    .build();
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, inherit("1.2.0")).unwrap();
    assert_eq!(plan["quick"], true);
    h.set_setting("releasePolicy", r#""days""#);
    let manifest = read(&h, "b/Cargo.toml");
    assert_eq!(
        call(&h, &mut p, json!({"op":"apply","token":plan["token"]})).unwrap_err(),
        "Confirm this change in the review first."
    );
    assert_eq!(read(&h, "b/Cargo.toml"), manifest);
}

#[test]
fn an_unconfirmed_change_is_refused() {
    let h = fixture();
    let mut p = Panel::default();
    let unconfirmed = "Confirm this change in the review first.";
    let send = |p: &mut Panel, plan: &Value| {
        call(&h, p, json!({"op":"apply","token":plan["token"]})).unwrap_err()
    };

    let plan = preview(&h, &mut p, remove()).unwrap();
    assert_eq!(send(&mut p, &plan), unconfirmed);

    let plan = preview(&h, &mut p, remove()).unwrap();
    confirm(&h, &mut p, &json!("0".repeat(32)));
    assert_eq!(send(&mut p, &plan), unconfirmed);

    // A confirmation does not outlive its preview.
    let first = preview(&h, &mut p, remove()).unwrap();
    confirm(&h, &mut p, &first["token"]);
    let second = preview(&h, &mut p, remove()).unwrap();
    assert_eq!(send(&mut p, &second), unconfirmed);

    assert_eq!(read(&h, ROOT), ROOT_TEXT);
    assert_eq!(read(&h, "a/Cargo.toml"), A);
}

#[test]
fn an_expired_preview_says_so() {
    let h = fixture();
    let mut old = Panel::default();
    let plan = preview(&h, &mut old, remove()).unwrap();
    let expired = "This preview expired. Preview the changes again.";

    let mut new = Panel::default();
    assert_eq!(apply(&h, &mut new, &plan).unwrap_err(), expired);
    let first = preview(&h, &mut new, remove()).unwrap();
    assert_ne!(first["token"], plan["token"]);
    assert_eq!(apply(&h, &mut new, &plan).unwrap_err(), expired);
    assert_eq!(read(&h, ROOT), ROOT_TEXT);
}

#[test]
fn a_selection_of_own_and_inherited_entries_says_how_to_split_it() {
    let own_first = World {
        root: "1.0",
        a: Some(("1.0", &["1.0.0"])),
        b: Some((SHARED, &["1.0.0"])),
        ..World::default()
    };
    let own_last = World {
        root: "1.0",
        a: Some((SHARED, &["1.0.0"])),
        b: Some(("1.0", &["1.0.0"])),
        ..World::default()
    };
    // The page names the action from the first entry it finds.
    for (world, action, own, inherited) in [
        (own_first, "upgrade", "a", "b"),
        (own_last, "update", "b", "a"),
    ] {
        let h = world.build();
        let error = preview(
            &h,
            &mut Panel::default(),
            change(action, &["a", "b"], "2.0.0"),
        )
        .expect_err(action);
        assert_eq!(
            error,
            format!(
                "These members have their own version of sample: {own}. These inherit it from the workspace: {inherited}. Select only one of the two groups."
            )
        );
    }
}

#[test]
fn own_and_inherited_entries_change_together() {
    let world = |root, own, installed| World {
        root,
        a: Some((own, installed)),
        b: Some((SHARED, installed)),
        ..World::default()
    };
    let old: &[&str] = &["1.0.0"];
    let new: &[&str] = &["1.1.0"];
    for (root, own, installed, version, command, quick) in [
        ("1.0", "1.0", old, "1.1.0", "sample@1.1.0", true),
        ("1.0", "=1.0.0", old, "1.1.0", "sample@=1.1.0", true),
        ("1.0", "1.0", new, "1.0.0", "sample@1.0.0", false),
        (">=1", "1.0", old, "1.1.0", "sample@1.1.0", false),
    ] {
        // The page names the action from the first entry it finds.
        for action in ["update", "upgrade"] {
            for members in [["a", "b"], ["b", "a"]] {
                let h = world(root, own, installed).build();
                let msg = change(action, &members, version);
                let plan = preview(&h, &mut Panel::default(), msg).unwrap();
                assert_eq!(
                    plan["preview"],
                    format!(
                        "$ cargo add {command} -p a\nok\n$ cargo update -p sample --precise {version}"
                    ),
                    "{root} {own} {action} {members:?}"
                );
                assert_eq!(plan["quick"], quick, "{root} {own} {action} {members:?}");
            }
        }
    }

    // The version is outside the shared requirement: two different changes.
    for root in ["~1.0", "=1.0.0"] {
        for action in ["update", "upgrade"] {
            for members in [["a", "b"], ["b", "a"]] {
                let h = world(root, "1.0", old).build();
                let before = [ROOT, "a/Cargo.toml", "b/Cargo.toml"].map(|path| read(&h, path));
                let msg = change(action, &members, "1.1.0");
                let error = preview(&h, &mut Panel::default(), msg).unwrap_err();
                assert!(
                    error.starts_with("These members have their own version of sample: a."),
                    "{error}"
                );
                let after = [ROOT, "a/Cargo.toml", "b/Cargo.toml"].map(|path| read(&h, path));
                assert_eq!(after, before);
            }
        }
    }
}

#[test]
fn a_shared_pin_asks_for_the_workspace_change_and_then_the_review() {
    let h = World {
        root: "=1.0.0",
        a: Some((SHARED, &["1.0.0"])),
        b: Some((SHARED, &["1.0.0"])),
        ..World::default()
    }
    .build();
    let mut p = Panel::default();
    let reply = preview(&h, &mut p, change("update", &["a"], "1.1.0")).unwrap();
    assert_eq!(reply["sharedRequirement"], true);
    let plan = preview(&h, &mut p, shared("1.1.0")).unwrap();
    assert_eq!(plan["quick"], false);
}

#[test]
fn a_workspace_update_over_several_installed_versions_names_them() {
    let h = World {
        root: ">=1",
        a: Some((SHARED, &["1.0.0"])),
        b: Some((SHARED, &["2.0.0"])),
        ..World::default()
    }
    .build();
    assert_eq!(
        preview(&h, &mut Panel::default(), shared("3.0.0")).unwrap_err(),
        "sample has several installed versions in this workspace (1.0.0, 2.0.0), so there is no single one to update. Narrow its requirement in the root Cargo.toml until one remains, then try again."
    );
}

#[test]
fn a_workspace_update_needs_an_installed_version() {
    let h = World {
        root: "1",
        ..World::default()
    }
    .build();
    assert_eq!(
        preview(&h, &mut Panel::default(), shared("1.1.0")).unwrap_err(),
        "Choose a new declaration or a resolved workspace update."
    );
}

/// The root manifest declares the crate twice, and only one is asked for.
#[test]
fn a_workspace_update_finds_the_declaration_by_its_key() {
    let h = World {
        root: "1",
        a: Some((SHARED, &["1.0.0"])),
        ..World::default()
    }
    .build();
    let other = "other = { package = 'sample', version = '2' }\nsample = ";
    h.add_file(ROOT, &read(&h, ROOT).replace("sample = ", other));
    let plan = preview(&h, &mut Panel::default(), shared("1.1.0")).unwrap();
    assert_eq!(plan["summary"], "Update Cargo.lock for a.");
    assert_eq!(
        plan["preview"],
        "$ cargo update -p sample@1.0.0 --precise 1.1.0\nok"
    );
}

/// Without one installed version, Cargo gets the crate's name alone.
#[test]
fn an_update_names_a_version_only_when_there_is_one() {
    for (installed, spec) in [
        (&["1.0.0"][..], "sample@1.0.0"),
        (&[], "sample"),
        (&["1.0.0", "1.1.0"], "sample"),
    ] {
        let h = World {
            root: "1",
            a: Some((SHARED, installed)),
            ..World::default()
        }
        .build();
        let msg = change("update", &["a"], "1.2.0");
        let plan = preview(&h, &mut Panel::default(), msg).unwrap();
        assert_eq!(
            plan["preview"],
            format!("$ cargo update -p {spec} --precise 1.2.0\nok"),
            "{installed:?}"
        );
    }
}

/// `b` has the new requirement already, so its command may write nothing.
#[test]
fn a_requirement_that_is_there_already_goes_first() {
    for members in [["a", "b"], ["b", "a"]] {
        let h = World {
            a: Some(("1.0", &["1.1.0"])),
            b: Some(("1.1.0", &["1.1.0"])),
            ..World::default()
        }
        .build();
        let msg = change("upgrade", &members, "1.1.0");
        let plan = preview(&h, &mut Panel::default(), msg).unwrap();
        assert_eq!(
            plan["preview"],
            "$ cargo add sample@1.1.0 -p b\nok\n$ cargo add sample@1.1.0 -p a\nok\n$ cargo update -p sample --precise 1.1.0",
            "{members:?}"
        );
    }
}

/// An entry of `sample` for one target only.
fn for_target() -> Value {
    let mut entry = entry(None, "^1", REG);
    entry["target"] = json!("cfg(unix)");
    entry
}

#[test]
fn a_renamed_or_target_entry_gets_no_new_feature_choice() {
    for (entry, error) in [
        (
            entry(Some("other"), "^1", REG),
            "Cannot replace a path, Git or renamed dependency",
        ),
        (
            for_target(),
            "Edit target-specific dependencies in Cargo.toml",
        ),
    ] {
        let h = World::default().build();
        members(&h, json!([entry]), json!([]));
        let update = |features: Value, defaults: bool| {
            let mut msg = change("update", &["a"], "1.1.0");
            msg["features"] = features;
            msg["defaults"] = json!(defaults);
            preview(&h, &mut Panel::default(), msg)
        };
        // The version alone needs no change of the entry.
        let plan = update(json!([]), true).unwrap();
        assert_eq!(
            plan["preview"],
            "$ cargo update -p sample --precise 1.1.0\nok"
        );
        for (case, plan) in [
            ("a feature", update(json!(["std"]), true)),
            ("no default features", update(json!([]), false)),
        ] {
            assert_eq!(plan.expect_err(case), error, "{case}");
        }
    }
}

#[test]
fn a_removal_needs_one_entry_for_every_target() {
    let own = || entry(None, "^1", REG);
    for (case, entries, removes) in [
        ("one", json!([own()]), true),
        (
            "two names",
            json!([own(), entry(Some("other"), "^1", REG)]),
            false,
        ),
        ("one target", json!([for_target()]), false),
    ] {
        let h = World::default().build();
        members(&h, entries, json!([]));
        let plan = preview(&h, &mut Panel::default(), change("remove", &["a"], ""));
        if removes {
            assert_eq!(
                plan.unwrap()["preview"],
                "$ cargo remove sample -p a\nok",
                "{case}"
            );
        } else {
            assert_eq!(
                plan.expect_err(case),
                "Edit target-specific dependencies in Cargo.toml",
                "{case}"
            );
        }
    }
}
