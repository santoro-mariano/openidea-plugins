//! Real Cargo against the local registry in `registry/`, offline and with a
//! private `CARGO_HOME`. A `MockHost` handler cannot change the mock's files,
//! so `cargo` in `lib.rs` copies them to a folder before each run and back
//! after it.
use super::*;
use std::{cell::RefCell, fs, path::Path, path::PathBuf, process::Command, rc::Rc};
use tempfile::TempDir;

struct Disk {
    host: Rc<MockHost>,
    dir: PathBuf,
}
const PATHS: [&str; 4] = [ROOT, "a/Cargo.toml", "b/Cargo.toml", LOCK];
thread_local! {
    static DISK: RefCell<Option<Rc<Disk>>> = const { RefCell::new(None) };
}

pub fn sync_out() {
    let Some(disk) = DISK.with_borrow(Clone::clone) else {
        return;
    };
    let project = disk.host.invocation().project().unwrap();
    for path in PATHS {
        if let Ok(text) = project.read_file(path) {
            fs::write(disk.dir.join(path), text).unwrap();
        }
    }
}
pub fn sync_in(_: &[String]) {
    let Some(disk) = DISK.with_borrow(Clone::clone) else {
        return;
    };
    for path in PATHS {
        if let Ok(text) = fs::read_to_string(disk.dir.join(path)) {
            disk.host.add_file(path, &text);
        }
    }
}

fn real(dir: &Path, args: &[String]) -> ProcessOutput {
    let out = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(dir)
        .env("CARGO_HOME", dir.join("home"))
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    ProcessOutput {
        status: out.status.code(),
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

struct Fixture {
    host: Rc<MockHost>,
    panel: Panel,
    _tmp: TempDir,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        DISK.take();
    }
}

#[derive(Default)]
struct Setup {
    shared: &'static str,
    a: &'static str,
    b: &'static str,
}

impl Setup {
    /// A workspace with members `a` and `b`, its 1.x `sample` locked at 1.0.0.
    fn build(self) -> Fixture {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target = manifest_dir.join("../../target");
        fs::create_dir_all(&target).unwrap();
        let tmp = tempfile::Builder::new()
            .prefix("crates ")
            .tempdir_in(target)
            .unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let host = Rc::new(MockHost::install().with_capabilities(&[
            "project.read",
            "process:cargo",
            "project.write",
        ]));
        host.set_project_root(Some(dir.to_str().unwrap()));
        fs::create_dir_all(dir.join(".cargo")).unwrap();
        fs::write(
            dir.join(".cargo/config.toml"),
            format!(
                "[source.crates-io]\nreplace-with = 'fixture'\n[source.fixture]\nlocal-registry = '{}'\n",
                manifest_dir.join("src/tests/registry").display()
            ),
        )
        .unwrap();
        let mut files = vec![(
            ROOT,
            format!(
                "[workspace]\nmembers = ['a', 'b']\nresolver = '3'\n[workspace.dependencies]\n{}",
                self.shared
            ),
        )];
        for (name, path, dependencies) in
            [("a", "a/Cargo.toml", self.a), ("b", "b/Cargo.toml", self.b)]
        {
            fs::create_dir_all(dir.join(name).join("src")).unwrap();
            fs::write(dir.join(name).join("src/lib.rs"), "").unwrap();
            files.push((
                path,
                format!(
                    "[package]\nname = '{name}'\nversion = '0.1.0'\nedition = '2024'\n[dependencies]\n{dependencies}"
                ),
            ));
        }
        for (path, text) in &files {
            fs::write(dir.join(path), text).unwrap();
            host.add_file(path, text);
        }
        let run = |args: &[&str]| {
            let out = real(&dir, &words(args));
            assert_eq!(out.status, Some(0), "{args:?} {}", out.stderr);
        };
        run(&["generate-lockfile"]);
        if fs::read_to_string(dir.join(LOCK))
            .unwrap()
            .contains("version = \"1.2.0\"")
        {
            run(&["update", "-p", "sample@1.2.0", "--precise", "1.0.0"]);
        }
        host.add_file(LOCK, &fs::read_to_string(dir.join(LOCK)).unwrap());
        let folder = dir.clone();
        host.on_process("cargo", move |args, _| Ok(real(&folder, args)));
        DISK.set(Some(Rc::new(Disk {
            host: host.clone(),
            dir,
        })));
        Fixture {
            host,
            panel: Panel::default(),
            _tmp: tmp,
        }
    }
}

impl Fixture {
    fn change(&mut self, msg: Value) -> Value {
        let plan = preview(&self.host, &mut self.panel, msg).unwrap();
        apply(&self.host, &mut self.panel, &plan).unwrap()
    }
    /// The versions of `sample` in the lockfile.
    fn locked(&self) -> Vec<String> {
        let lock = workspace::parse(&read(&self.host, LOCK)).unwrap();
        lock["package"]
            .as_array_of_tables()
            .unwrap()
            .iter()
            .filter(|p| p["name"].as_str() == Some("sample"))
            .map(|p| p["version"].as_str().unwrap().to_owned())
            .collect()
    }
}

const INHERIT: &str = "sample.workspace = true\n";

fn shared(version: &str) -> Value {
    json!({"action":"update","destination":"root","name":"sample","members":[],"kind":"normal","version":version})
}
fn member(action: &str, members: &[&str], version: &str) -> Value {
    json!({"action":action,"destination":"member","name":"sample","members":members,"kind":"normal","version":version})
}
#[test]
fn real_cargo_shared_breaking_update() {
    for (entry, chosen, expected) in [
        ("sample = '1.0' # keep\n", "2.0.0", "2.0.0"),
        (
            "sample = { version = '=1.0.0' } # keep\n",
            "2.0.0",
            "=2.0.0",
        ),
        ("sample = '1.0' # keep\n", "1.1.0", "1.0"),
        ("sample = '1.0' # keep\n", "3.0.0-beta.1", "3.0.0-beta.1"),
    ] {
        let mut f = Setup {
            shared: entry,
            a: INHERIT,
            ..Setup::default()
        }
        .build();
        let result = f.change(shared(chosen));
        assert!(result["error"].is_null(), "{chosen}: {result}");
        let root = read(&f.host, ROOT);
        let doc = workspace::parse(&root).unwrap();
        let entry = &doc["workspace"]["dependencies"]["sample"];
        assert_eq!(
            entry.as_str().or_else(|| entry["version"].as_str()),
            Some(expected),
            "{root}"
        );
        assert!(root.contains("# keep"), "{root}");
        assert_eq!(f.locked(), [chosen]);
    }

    // Another member keeps its own line.
    let mut other = Setup {
        shared: "sample = '1.0'\n",
        a: INHERIT,
        b: "sample = '1'\n",
    }
    .build();
    let result = other.change(shared("2.0.0"));
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(other.locked(), ["1.0.0", "2.0.0"]);
    drop(other);

    for (action, chosen) in [
        ("upgrade", "2.0.0"),
        ("update", "2.0.0"),
        ("update", "1.1.0"),
    ] {
        let mut f = Setup {
            a: "sample = '1.0'\n",
            ..Setup::default()
        }
        .build();
        let result = f.change(member(action, &["a"], chosen));
        assert!(result["error"].is_null(), "{action} {chosen}: {result}");
        assert_eq!(f.locked(), [chosen], "{action}");
    }
}
