//! Real Cargo against the local registry in `registry/`, offline and with a
//! private `CARGO_HOME`. A `MockHost` handler cannot change the mock's files,
//! so `cargo` in `lib.rs` copies them to a folder before each run and back
//! after it.
use super::*;
use std::{cell::RefCell, fs, path::Path, path::PathBuf, process::Command, rc::Rc};
use tempfile::TempDir;

type Hook = Box<dyn Fn(&MockHost, &[String])>;
struct Disk {
    host: Rc<MockHost>,
    dir: PathBuf,
    paths: Vec<&'static str>,
    after: RefCell<Hook>,
}
thread_local! {
    static DISK: RefCell<Option<Rc<Disk>>> = const { RefCell::new(None) };
}

pub fn sync_out() {
    let Some(disk) = DISK.with_borrow(Clone::clone) else {
        return;
    };
    let project = disk.host.invocation().project().unwrap();
    for path in &disk.paths {
        if let Ok(text) = project.read_bytes(path) {
            fs::write(disk.dir.join(path), text).unwrap();
        }
    }
}
pub fn sync_in(args: &[String]) {
    let Some(disk) = DISK.with_borrow(Clone::clone) else {
        return;
    };
    for path in &disk.paths {
        if let Ok(text) = fs::read_to_string(disk.dir.join(path)) {
            disk.host.add_file(path, &text);
        }
    }
    (disk.after.borrow())(&disk.host, args);
}

fn real(dir: &Path, args: &[String]) -> ProcessOutput {
    run_cargo(dir, args, true)
}
fn run_cargo(dir: &Path, args: &[String], offline: bool) -> ProcessOutput {
    let out = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(dir)
        .env("CARGO_HOME", dir.join("home"))
        .env("CARGO_NET_OFFLINE", offline.to_string())
        .output()
        .unwrap();
    ProcessOutput {
        status: out.status.code(),
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

pub struct Fixture {
    pub host: Rc<MockHost>,
    pub panel: Panel,
    disk: Rc<Disk>,
    _tmp: TempDir,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        DISK.take();
    }
}

struct Setup {
    shared: &'static str,
    a: &'static str,
    b: &'static str,
    /// A third member, when not empty.
    c: &'static str,
    /// The version of a `sample` in the folder `mine`, for members to name.
    fork: &'static str,
    /// What that package is called.
    fork_name: &'static str,
    /// The `sample` that a folder outside the workspace needs, when not empty.
    outer: &'static str,
    lock: &'static str,
    /// One package `a` at the root, without `[workspace]`.
    single: bool,
    mock_lock: bool,
    write: bool,
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            shared: "",
            a: "",
            b: "",
            c: "",
            fork: "",
            fork_name: "sample",
            outer: "",
            lock: "1.0.0",
            single: false,
            mock_lock: true,
            write: true,
        }
    }
}

/// A second registry, named `other`, with the same crates as crates.io.
const OTHER_REGISTRY: &str = "[registries.other]\nindex = 'https://example.org/index'\n[source.other]\nregistry = 'https://example.org/index'\nreplace-with = 'fixture'\n";

/// A `sample` of our own, at this version.
fn write_sample(dir: &Path, version: &str) {
    write_package(dir, "sample", version);
}
fn write_package(dir: &Path, name: &str, version: &str) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), "").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = '{name}'\nversion = '{version}'\nedition = '2024'\n[features]\ndefault = ['std']\nstd = []\n"),
    )
    .unwrap();
}

/// A folder without the `\\?\` of Windows and with `/`. The fixtures write to it,
/// so it does not use the plugin's own code.
fn plain(folder: &str) -> String {
    let folder = folder.strip_prefix(r"\\?\").unwrap_or(folder);
    folder.replace('\\', "/")
}

/// The address of a folder for Cargo. It has three slashes before a drive too.
fn file_url(folder: &str) -> String {
    let folder = plain(folder);
    format!("file:///{}", folder.trim_start_matches('/'))
}

/// A Git repository with one branch for each version of `sample`. Its commits
/// are signed with a key made here, whatever the user's Git configuration says.
/// Git reads a backslash in its configuration as an escape, so the paths are text
/// with `/` on every system.
fn repository(dir: &Path, branches: &[(&str, &str)]) -> String {
    let dir = dir.to_str().unwrap();
    let folder = format!("{dir}/repository");
    let (config, key) = (format!("{dir}/gitconfig"), format!("{dir}/key"));
    let run = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .args(args)
            .current_dir(&folder)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{program} {args:?} {stderr}");
    };
    fs::create_dir_all(&folder).unwrap();
    run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-f", &key]);
    fs::write(
        &config,
        format!("[user]\n\tname = Test\n\temail = test@example.org\n\tsigningkey = \"{key}\"\n[gpg]\n\tformat = ssh\n[commit]\n\tgpgsign = true\n"),
    )
    .unwrap();
    run("git", &["init", "-q", "-b", "first"]);
    for (branch, version) in branches {
        run("git", &["checkout", "-q", "-B", branch]);
        write_sample(Path::new(&folder), version);
        run("git", &["add", "."]);
        run("git", &["commit", "-q", "-m", version]);
    }
    file_url(&folder)
}

impl Setup {
    /// A workspace with members `a`, `b` and maybe `c`, its 1.x `sample` locked at `lock`.
    fn build(self) -> Fixture {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target = manifest_dir.join("../../target");
        fs::create_dir_all(&target).unwrap();
        let mut folder = tempfile::Builder::new();
        folder.prefix("crates ");
        // Below `target`, Cargo would look for a single crate in this repository's workspace.
        let tmp = if self.single {
            folder.tempdir()
        } else {
            folder.tempdir_in(target)
        }
        .unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        // Windows puts `\\?\` before such a path, and Git cannot read it.
        let dir = PathBuf::from(plain(dir.to_str().unwrap()));
        assert!(dir.is_absolute(), "{}", dir.display());
        let mut capabilities = vec!["project.read", "process:cargo"];
        if self.write {
            capabilities.push("project.write");
        }
        let host = Rc::new(MockHost::install().with_capabilities(&capabilities));
        host.set_project_root(Some(dir.to_str().unwrap()));
        fs::create_dir_all(dir.join(".cargo")).unwrap();
        fs::write(
            dir.join(".cargo/config.toml"),
            format!(
                "[source.crates-io]\nreplace-with = 'fixture'\n[source.fixture]\nlocal-registry = '{}'\n{OTHER_REGISTRY}",
                manifest_dir.join("src/tests/registry").display()
            ),
        )
        .unwrap();
        let mut files = vec![];
        let mut packages = vec![("a", ROOT, self.a)];
        if !self.single {
            let third = if self.c.is_empty() { "" } else { ", 'c'" };
            let mut exclude = "";
            if !self.fork.is_empty() {
                exclude = "exclude = ['mine', 'outer']\n";
                write_package(&dir.join("mine"), self.fork_name, self.fork);
            }
            if !self.outer.is_empty() {
                let outer = dir.join("outer");
                write_package(&outer, "outer", "0.1.0");
                let path = outer.join(ROOT);
                let needs = format!("[dependencies]\nsample = '{}'\n", self.outer);
                fs::write(&path, fs::read_to_string(&path).unwrap() + &needs).unwrap();
            }
            files.push((
                ROOT,
                format!(
                    "[workspace]\nmembers = ['a', 'b'{third}]\n{exclude}resolver = '3'\n[workspace.dependencies]\n{}",
                    self.shared
                ),
            ));
            packages = vec![("a", "a/Cargo.toml", self.a), ("b", "b/Cargo.toml", self.b)];
            if !self.c.is_empty() {
                packages.push(("c", "c/Cargo.toml", self.c));
            }
        }
        for (name, path, dependencies) in packages {
            let folder = dir.join(path).parent().unwrap().join("src");
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("lib.rs"), "").unwrap();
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
            .contains(&format!("version = \"1.2.0\"\nsource = \"{REG}\""))
        {
            let spec = format!("{REG}#sample@1.2.0");
            run(&["update", "-p", &spec, "--precise", self.lock]);
        }
        let mut paths: Vec<_> = files.iter().map(|(path, _)| *path).collect();
        if self.mock_lock {
            paths.push(LOCK);
            host.add_file(LOCK, &fs::read_to_string(dir.join(LOCK)).unwrap());
        }
        let folder = dir.clone();
        host.on_process("cargo", move |args, _| Ok(real(&folder, args)));
        let disk = Rc::new(Disk {
            host: host.clone(),
            dir,
            paths,
            after: RefCell::new(Box::new(|_, _| {})),
        });
        DISK.set(Some(disk.clone()));
        Fixture {
            host,
            panel: Panel::default(),
            disk,
            _tmp: tmp,
        }
    }
}

fn changes_files(args: &[String]) -> bool {
    !args.iter().any(|a| a == "--dry-run")
}

impl Fixture {
    /// A mock with a Cargo of its own, which now writes the requirement of each
    /// `cargo add` as the member's only entry.
    pub fn with_fake_cargo(host: MockHost) -> Self {
        let write = |host: &MockHost, args: &[String]| {
            if args[0] == "add" && changes_files(args) {
                let (name, requirement) = args[1].split_once('@').unwrap();
                let dev = args.iter().any(|a| a == "--dev");
                let section = if dev {
                    "dev-dependencies"
                } else {
                    "dependencies"
                };
                let text = format!("[{section}]\n{name} = \"{requirement}\"\n");
                host.add_file(&format!("{}/Cargo.toml", args.last().unwrap()), &text);
            }
        };
        let f = Self::with_folder(host, TempDir::new().unwrap(), vec![]);
        f.after(write);
        f
    }
    /// A mock whose Cargo works in this folder. These files are copied to it before
    /// each run and back after it.
    pub fn with_folder(host: MockHost, tmp: TempDir, paths: Vec<&'static str>) -> Self {
        let host = Rc::new(host);
        let disk = Rc::new(Disk {
            host: host.clone(),
            dir: tmp.path().into(),
            paths,
            after: RefCell::new(Box::new(|_, _| {})),
        });
        DISK.set(Some(disk.clone()));
        Self {
            host,
            panel: Panel::default(),
            disk,
            _tmp: tmp,
        }
    }
    pub fn change(&mut self, msg: Value) -> Value {
        let plan = preview(&self.host, &mut self.panel, msg).unwrap();
        apply(&self.host, &mut self.panel, &plan).unwrap()
    }
    /// Makes the `cargo add` for `member` fail after the earlier commands ran.
    fn fail_add_for(&self, member: &'static str) {
        let dir = self.disk.dir.clone();
        self.host.on_process("cargo", move |args, _| {
            if args[0] == "add" && args.last().is_some_and(|a| a == member) && changes_files(args) {
                return Ok(ProcessOutput {
                    status: Some(101),
                    stdout: String::new(),
                    stderr: "the second add failed".into(),
                });
            }
            Ok(real(&dir, args))
        });
    }
    /// Makes `cargo <name>` for `member` say it failed after it did its work.
    fn fail_late(&self, name: &'static str, member: &'static str) {
        let dir = self.disk.dir.clone();
        self.host.on_process("cargo", move |args, _| {
            let mut out = real(&dir, args);
            if args[0] == name && args.last().is_some_and(|a| a == member) {
                out.status = Some(101);
                out.stderr = "failed late".into();
            }
            Ok(out)
        });
    }
    /// Opens a saved file: the editor keeps this text when Cargo writes the file.
    fn open(&self, path: &str) {
        let text = disk(&self.host, path);
        self.host.open_editor(path, "toml", &text, &[]);
    }
    /// Lets `cargo add` for `member` do its work and then ends it with `outcome`.
    fn stop_add_for(
        &self,
        member: &'static str,
        outcome: impl Fn() -> Result<ProcessOutput, Error> + 'static,
    ) {
        let dir = self.disk.dir.clone();
        self.host.on_process("cargo", move |args, _| {
            let out = real(&dir, args);
            if args[0] == "add" && changes_files(args) && args.last().unwrap() == member {
                return outcome();
            }
            Ok(out)
        });
    }
    /// Makes Cargo refuse the dependency graph, as while a crate is not downloaded.
    fn without_graph(&self) {
        let dir = self.disk.dir.clone();
        self.host.on_process("cargo", move |args, _| {
            if args[0] == "metadata" && !args.iter().any(|a| a == "--no-deps") {
                return Ok(ProcessOutput {
                    status: Some(101),
                    stdout: String::new(),
                    stderr: "the graph is not available".into(),
                });
            }
            Ok(real(&dir, args))
        });
    }
    /// Gives the dependency graph again.
    fn with_graph(&self) {
        let dir = self.disk.dir.clone();
        self.host
            .on_process("cargo", move |args, _| Ok(real(&dir, args)));
    }
    /// Runs Cargo in the project, as from a terminal.
    fn cargo(&self, args: &[&str]) {
        let args = words(args);
        sync_out();
        let out = real(&self.disk.dir, &args);
        assert_eq!(out.status, Some(0), "{args:?} {}", out.stderr);
        sync_in(&args);
    }
    /// Writes Cargo.lock again. Only here may Cargo fetch a Git repository.
    fn fetch(&self) {
        let args = words(&["generate-lockfile"]);
        sync_out();
        let out = run_cargo(&self.disk.dir, &args, false);
        assert_eq!(out.status, Some(0), "{}", out.stderr);
        sync_in(&args);
    }
    /// Replaces crates.io's `sample` with a folder at this version.
    fn patch(&self, version: &str) {
        self.add_patch(version);
        self.cargo(&["generate-lockfile"]);
    }
    /// Only writes that patch, so Cargo.lock keeps the versions it has.
    fn add_patch(&self, version: &str) {
        write_sample(&self.disk.dir.join("patched"), version);
        self.append(ROOT, "[patch.crates-io]\nsample = { path = 'patched' }\n");
    }
    /// Does the same in Cargo's configuration file, which the panel does not read.
    fn patch_in_config(&self, version: &str) {
        write_sample(&self.disk.dir.join("patched"), version);
        let path = self.disk.dir.join(".cargo/config.toml");
        let config = fs::read_to_string(&path).unwrap();
        let patch = "[patch.crates-io]\nsample = { path = 'patched' }\n";
        fs::write(path, config + patch).unwrap();
        self.cargo(&["generate-lockfile"]);
    }
    /// Adds text to a file by hand.
    fn append(&self, path: &str, text: &str) {
        let old = disk(&self.host, path);
        self.host.add_file(path, &format!("{old}{text}"));
    }
    fn after(&self, hook: impl Fn(&MockHost, &[String]) + 'static) {
        *self.disk.after.borrow_mut() = Box::new(hook);
    }
    fn files(&self) -> Vec<String> {
        let paths = self.disk.paths.iter();
        paths.map(|path| disk(&self.host, path)).collect()
    }
    /// Runs the previewed commands for real only, so a refusal shows on apply.
    fn skip_dry_runs(&self) {
        let dir = self.disk.dir.clone();
        self.host.on_process("cargo", move |args, _| {
            if changes_files(args) {
                return Ok(real(&dir, args));
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });
    }
    /// The members `cargo add` ran for, dry runs aside.
    fn added(&self) -> Vec<String> {
        let runs = self.host.process_runs();
        let adds = runs
            .iter()
            .filter(|run| run.args[0] == "add" && changes_files(&run.args));
        adds.map(|run| run.args.last().unwrap().clone()).collect()
    }
    /// The requirement of `name` in one section of a manifest.
    fn requirement(&self, path: &str, section: &str, name: &str) -> String {
        let doc = workspace::parse(&disk(&self.host, path)).unwrap();
        let entry = &doc[section][name];
        let version = entry.as_str().or_else(|| entry["version"].as_str());
        version.unwrap().to_owned()
    }
    /// The features one member's `[dependencies]` entry names, and its `default-features`.
    fn choices(&self, member: &str) -> (Vec<String>, Option<bool>) {
        let doc = workspace::parse(&disk(&self.host, &format!("{member}/Cargo.toml"))).unwrap();
        let entry = &doc["dependencies"]["sample"];
        let names = entry.get("features").and_then(|f| f.as_array());
        (
            names
                .into_iter()
                .flatten()
                .map(|f| f.as_str().unwrap().to_owned())
                .collect(),
            entry.get("default-features").and_then(|v| v.as_bool()),
        )
    }
    fn inherits(&self, member: &str) -> bool {
        let doc = workspace::parse(&disk(&self.host, &format!("{member}/Cargo.toml"))).unwrap();
        workspace::inherits(&doc["dependencies"]["sample"])
    }
    /// The versions of `sample` in the lockfile.
    fn locked(&self) -> Vec<String> {
        self.versions("sample")
    }
    /// The commands that change files, in their order.
    fn commands(&self) -> Vec<String> {
        let runs = self.host.process_runs();
        let runs = runs
            .iter()
            .filter(|run| run.args[0] != "metadata" && changes_files(&run.args));
        runs.map(|run| run.args.join(" ")).collect()
    }
    /// Name, rename, requirement and kind of each dependency, as Cargo reads them.
    fn entries_of(&self, member: &str) -> Vec<Value> {
        let args = words(&[
            "metadata",
            "--format-version",
            "1",
            "--offline",
            "--no-deps",
        ]);
        sync_out();
        let out = real(&self.disk.dir, &args);
        assert_eq!(out.status, Some(0), "{}", out.stderr);
        let metadata: Value = serde_json::from_str(&out.stdout).unwrap();
        let packages = metadata["packages"].as_array().unwrap();
        let package = packages.iter().find(|p| p["name"] == member).unwrap();
        let dependencies = package["dependencies"].as_array().unwrap().iter();
        dependencies
            .map(|d| json!([d["name"], d["rename"], d["req"], d["kind"]]))
            .collect()
    }
    /// The versions of `sample` that Cargo.lock lists for a member.
    fn versions_of(&self, member: &str) -> Vec<String> {
        let lock = workspace::parse(&disk(&self.host, LOCK)).unwrap();
        let locked = workspace::locked_versions(&lock).unwrap();
        let key = (member.into(), "0.1.0".into(), "sample".into());
        let found = locked.get(&key).into_iter().flatten();
        found.map(|p| p.version.clone()).collect()
    }
    fn versions(&self, name: &str) -> Vec<String> {
        let lock = workspace::parse(&disk(&self.host, LOCK)).unwrap();
        lock["package"]
            .as_array_of_tables()
            .unwrap()
            .iter()
            .filter(|p| p["name"].as_str() == Some(name))
            .map(|p| p["version"].as_str().unwrap().to_owned())
            .collect()
    }
}

const INHERIT: &str = "sample.workspace = true\n";
const RANGE: &str = "sample = '>=1.0, <3'\n";

fn shared(version: &str) -> Value {
    json!({"action":"update","destination":"root","name":"sample","members":[],"kind":"normal","version":version})
}
fn member(action: &str, members: &[&str], version: &str) -> Value {
    json!({"action":action,"destination":"member","name":"sample","members":members,"kind":"normal","version":version})
}
type Read = (
    &'static str,
    Option<&'static str>,
    &'static str,
    Option<&'static str>,
);
/// What `entries_of` gives for these.
fn entries(list: &[Read]) -> Vec<Value> {
    list.iter().map(|entry| json!(entry)).collect()
}
fn error(result: &Value) -> &str {
    result["error"]
        .as_str()
        .unwrap_or_else(|| panic!("no error in {result}"))
}

#[test]
fn a_folder_has_the_same_form_of_address_on_every_system() {
    for (folder, url) in [
        ("/a b/repository", "file:///a b/repository"),
        (r"\\?\D:\a b\repository", "file:///D:/a b/repository"),
    ] {
        assert_eq!(file_url(folder), url);
    }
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
        // A tilde pin stays one, and Cargo still installs the chosen version.
        ("sample = '~1.0' # keep\n", "1.1.0", "~1.1.0"),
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
        ..Setup::default()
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

    // A member's own tilde pin, on both paths a member change can take.
    for action in ["upgrade", "update"] {
        let mut f = Setup {
            a: "sample = '~1.0'\n",
            ..Setup::default()
        }
        .build();
        let result = f.change(member(action, &["a"], "1.1.0"));
        assert!(result["error"].is_null(), "{action}: {result}");
        let manifest = read(&f.host, "a/Cargo.toml");
        assert!(manifest.contains(r#""~1.1.0""#), "{action}: {manifest}");
        assert_eq!(f.locked(), ["1.1.0"], "{action}");
    }
}

#[test]
fn real_cargo_failure_restores_every_file() {
    let two = || Setup {
        a: "sample = '1.0'\n",
        b: "sample = '1.0'\n",
        ..Setup::default()
    };
    let upgrade = || member("upgrade", &["a", "b"], "2.0.0");

    let mut f = two().build();
    let before = f.files();
    f.fail_add_for("b");
    let result = f.change(upgrade());
    assert!(error(&result).contains("the second add failed"), "{result}");
    assert_eq!(result["undo"], "Undo is not offered: the change failed.");
    assert_eq!(f.files(), before);
    let tasks = f.host.tasks();
    let reports: Vec<_> = tasks
        .last()
        .unwrap()
        .reports
        .iter()
        .map(|r| r.2.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(
        reports,
        [
            "cargo add sample@2.0.0 -p a",
            "cargo add sample@2.0.0 -p b",
            "Restoring files",
            "Restoring Cargo.lock",
            "Restoring a/Cargo.toml",
        ]
    );
    drop(f);

    // A failing lockfile update: another member needs a newer version of the chosen
    // line, in an entry the update leaves alone.
    let needs_newer = "other = { package = 'sample', version = '2.1' }\n";
    let mut newer = Setup {
        shared: "sample = '1.0'\n",
        a: INHERIT,
        b: needs_newer,
        ..Setup::default()
    }
    .build();
    let before = newer.files();
    let result = newer.change(shared("2.0.0"));
    error(&result);
    assert_eq!(newer.files(), before);
    drop(newer);

    // A manifest no Cargo command writes is left alone once edited by hand.
    let mut hand = Setup {
        shared: "sample = '1.0'\n",
        a: INHERIT,
        b: needs_newer,
        ..Setup::default()
    }
    .build();
    let before = hand.files();
    hand.after(|host, args| {
        if args[0] == "tree" {
            let text = read(host, ROOT);
            host.add_file(ROOT, &format!("{text}# by hand\n"));
        }
    });
    let result = hand.change(shared("2.0.0"));
    assert!(
        error(&result).contains("Could not restore Cargo.toml."),
        "{result}"
    );
    assert!(read(&hand.host, ROOT).contains("# by hand"));
    assert_eq!(read(&hand.host, LOCK), before[3]);
    drop(hand);

    let mut denied = Setup {
        write: false,
        ..two()
    }
    .build();
    denied.fail_add_for("b");
    let result = denied.change(upgrade());
    for part in [
        "the second add failed",
        "Could not restore a/Cargo.toml.",
        "Could not restore Cargo.lock.",
        "project.write",
    ] {
        assert!(error(&result).contains(part), "{part}: {result}");
    }
    drop(denied);

    // The first command fails, so the second member's manifest was never Cargo's:
    // a hand edit made meanwhile stays.
    let mut f = two().build();
    let before = f.files();
    f.fail_add_for("a");
    f.after(|host, args| {
        if args[0] == "add" && changes_files(args) {
            let text = read(host, "b/Cargo.toml");
            host.add_file("b/Cargo.toml", &format!("{text}# by hand\n"));
        }
    });
    let result = f.change(upgrade());
    assert!(
        error(&result).contains("Could not restore b/Cargo.toml."),
        "{result}"
    );
    assert_eq!(
        read(&f.host, "b/Cargo.toml"),
        format!("{}# by hand\n", before[2])
    );
    assert_eq!(read(&f.host, "a/Cargo.toml"), before[1]);
    assert_eq!(read(&f.host, LOCK), before[3]);
    drop(f);

    // A lockfile that did not exist stays, and one that cannot be read keeps Cargo's text.
    for created in [true, false] {
        let mut f = Setup {
            mock_lock: false,
            ..two()
        }
        .build();
        let before = read(&f.host, "a/Cargo.toml");
        f.fail_add_for("b");
        f.after(move |host, args| {
            if args[0] == "add" && changes_files(args) {
                if created {
                    host.add_file(LOCK, "version = 4\n");
                } else {
                    host.add_dir(LOCK);
                }
            }
        });
        let result = f.change(upgrade());
        assert!(error(&result).contains("the second add failed"), "{result}");
        assert_eq!(read(&f.host, "a/Cargo.toml"), before);
        if created {
            assert!(
                error(&result).contains("Cargo.lock was created and stays."),
                "{result}"
            );
        }
    }
}

#[test]
fn real_cargo_direct_install_beside_a_declaration_is_reviewed() {
    let mut f = Setup {
        shared: "sample = '1.0'\n",
        a: INHERIT,
        lock: "1.1.0",
        ..Setup::default()
    }
    .build();
    assert_eq!(f.locked(), ["1.1.0"]);
    let before = f.files();
    let plan = preview(&f.host, &mut f.panel, member("add", &["b"], "1.0.0")).unwrap();
    assert_eq!(plan["quick"], false, "{plan}");
    let summary = plan["summary"].as_str().unwrap();
    let moves = "Also moves sample to 1.0.0 in a.";
    assert!(summary.ends_with(moves), "{plan}");
    assert_eq!(
        call(
            &f.host,
            &mut f.panel,
            json!({"op":"apply","token":plan["token"]})
        )
        .unwrap_err(),
        "Confirm this change in the review first."
    );
    assert_eq!(f.files(), before);
    let result = f.change(member("add", &["b"], "1.0.0"));
    assert_eq!(result["moves"], "Also moved sample to 1.0.0 in a.");
}

#[test]
fn real_cargo_changes_and_restores_a_single_crate() {
    let build = || {
        Setup {
            single: true,
            a: "sample = '=1.0.0'\n",
            ..Setup::default()
        }
        .build()
    };
    for (change, manifest, locked) in [
        (
            member("upgrade", &["a"], "1.1.0"),
            "\"=1.1.0\"",
            vec!["1.1.0"],
        ),
        (member("remove", &["a"], ""), "", vec![]),
    ] {
        let mut f = build();
        let before = f.files();
        let result = f.change(change);
        assert!(result["error"].is_null(), "{result}");
        assert_eq!(result["undo"], "", "{result}");
        let root = read(&f.host, ROOT);
        assert!(root.contains(manifest), "{root}");
        assert_eq!(root.contains("sample"), !manifest.is_empty(), "{root}");
        assert_eq!(f.locked(), locked);
        let undone = call(&f.host, &mut f.panel, json!({"op":"undo"})).unwrap();
        assert_eq!(undone["undone"], true);
        assert_eq!(f.files(), before);
    }

    for (change, command) in [
        (member("upgrade", &["a"], "1.1.0"), "add"),
        (member("remove", &["a"], ""), "remove"),
    ] {
        let mut f = build();
        let before = f.files();
        f.fail_late(command, "a");
        let result = f.change(change);
        assert_eq!(error(&result), "failed late");
        assert_eq!(result["unchanged"], true, "{result}");
        assert_eq!(f.files(), before);
    }
}

#[test]
fn real_cargo_writes_to_an_open_file_are_noticed() {
    let two = || Setup {
        a: "sample = '1.0'\n",
        b: "sample = '1.0'\n",
        ..Setup::default()
    };
    // The mock refuses to write a file that is open, so this one stays changed.
    let mut f = two().build();
    f.open("a/Cargo.toml");
    f.fail_add_for("b");
    let result = f.change(member("upgrade", &["a", "b"], "2.0.0"));
    assert!(
        error(&result).contains("Could not restore a/Cargo.toml."),
        "{result}"
    );
    assert_eq!(result["unchanged"], false);
    assert!(
        !result["diff"].as_str().unwrap().contains("Every file"),
        "{result}"
    );
    drop(f);

    let mut f = two().build();
    let before = f.files();
    f.open("a/Cargo.toml");
    let result = f.change(member("upgrade", &["a"], "2.0.0"));
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(result["unchanged"], false);
    assert_eq!(result["undo"], "");
    let root = f.disk.dir.to_str().unwrap();
    let record = store::load(root).unwrap();
    assert_eq!(record.files["a/Cargo.toml"].0, before[1]);
    assert_eq!(record.files["a/Cargo.toml"].1, f.files()[1]);
    drop(f);

    // The version Cargo just locked is read from the disk too.
    let mut f = two().build();
    f.open(LOCK);
    let result = f.change(member("upgrade", &["a"], "2.0.0"));
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.locked(), ["1.0.0", "2.0.0"]);
}

#[test]
fn real_cargo_failed_removal_restores_the_declaration() {
    let loads = |f: &Fixture| {
        let project = f.host.invocation().project().unwrap();
        Workspace::load(&project).map(|info| info.workspace_deps.len())
    };
    // Cargo drops a declaration nobody inherits any more before it resolves.
    let mut f = Setup {
        shared: "sample = '1.0'\n",
        a: INHERIT,
        ..Setup::default()
    }
    .build();
    let b = disk(&f.host, "b/Cargo.toml");
    f.host
        .add_file("b/Cargo.toml", &format!("{b}missing = '1'\n"));
    let before = f.files();
    let result = f.change(member("remove", &["a"], ""));
    assert!(error(&result).contains("missing"), "{result}");
    assert_eq!(f.files(), before);
    assert_eq!(result["unchanged"], true);
    assert_eq!(loads(&f), Ok(1));
    drop(f);

    let mut f = Setup {
        shared: "sample = '1.0'\n",
        a: INHERIT,
        b: INHERIT,
        ..Setup::default()
    }
    .build();
    let before = f.files();
    f.fail_late("remove", "b");
    let result = f.change(member("remove", &["a", "b"], ""));
    assert_eq!(error(&result), "failed late");
    assert_eq!(f.files(), before);
    assert_eq!(loads(&f), Ok(1));
}

const PIN: &str = "sample = '=1.0.0'\n";

#[test]
fn real_cargo_finishes_an_update_of_several_requirements() {
    // Each first `cargo add` cannot resolve while another member has its old requirement.
    let two = |a, b| Setup {
        a,
        b,
        ..Setup::default()
    };
    let newer = |a, b| Setup {
        lock: "1.1.0",
        ..two(a, b)
    };
    let both: &[&str] = &["a", "b"];
    let all: &[&str] = &["a", "b", "c"];
    let range = "sample = '>=1.0, <1.1'\n";
    let early = "early = '1.0'\n";
    let mut pre = member("upgrade", both, "1.2.0-beta.1");
    pre["name"] = json!("early");
    let mut flags = member("upgrade", both, "1.1.0");
    flags["features"] = json!(["extra"]);
    flags["defaults"] = json!(false);
    for (case, setup, msg, requirements) in [
        (
            "exact",
            two(PIN, PIN),
            member("upgrade", both, "1.1.0"),
            vec!["=1.1.0", "=1.1.0"],
        ),
        (
            "exact, update",
            two(PIN, PIN),
            member("update", both, "1.1.0"),
            vec!["=1.1.0", "=1.1.0"],
        ),
        (
            "tilde",
            two("sample = '~1.0.0'\n", "sample = '~1.0.0'\n"),
            member("upgrade", both, "1.1.0"),
            vec!["~1.1.0", "~1.1.0"],
        ),
        (
            "exact beside plain, older",
            newer("sample = '=1.1.0'\n", "sample = '1.1'\n"),
            member("upgrade", both, "1.0.0"),
            vec!["=1.0.0", "1.0.0"],
        ),
        (
            "range",
            two(range, range),
            member("upgrade", both, "1.1.0"),
            vec!["1.1.0", "1.1.0"],
        ),
        (
            "pre-release",
            two(early, early),
            pre,
            vec!["1.2.0-beta.1", "1.2.0-beta.1"],
        ),
        ("features", two(PIN, PIN), flags, vec!["=1.1.0", "=1.1.0"]),
        (
            "three",
            Setup {
                c: PIN,
                ..two(PIN, PIN)
            },
            member("upgrade", all, "1.1.0"),
            vec!["=1.1.0", "=1.1.0", "=1.1.0"],
        ),
        (
            // `b` keeps its text, so its own run proves nothing while the others are pinned.
            // Cargo would rewrite other quotes.
            "one holds the requirement",
            Setup {
                c: "sample = '=1.1.0'\n",
                ..newer("sample = '=1.1.0'\n", "sample = \"1.0.0\"\n")
            },
            member("upgrade", all, "1.0.0"),
            vec!["=1.0.0", "1.0.0", "=1.0.0"],
        ),
        (
            "without project.write",
            Setup {
                write: false,
                ..two(PIN, PIN)
            },
            member("upgrade", both, "1.1.0"),
            vec!["=1.1.0", "=1.1.0"],
        ),
    ] {
        let mut f = setup.build();
        let name = msg["name"].as_str().unwrap().to_owned();
        let version = msg["version"].as_str().unwrap().to_owned();
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{case}: {result}");
        assert!(
            !result["diff"].as_str().unwrap().contains("error:"),
            "{case}: {result}"
        );
        for (member, expected) in ["a", "b", "c"].iter().zip(requirements) {
            let path = format!("{member}/Cargo.toml");
            let found = f.requirement(&path, "dependencies", &name);
            assert_eq!(found, expected, "{case}: {path}");
            if case == "features" {
                let text = disk(&f.host, &path);
                assert!(text.contains("default-features = false"), "{text}");
                assert!(text.contains("\"extra\""), "{text}");
            }
        }
        assert_eq!(f.versions(&name), [version], "{case}");
    }
}

#[test]
fn real_cargo_stops_at_a_failure_that_no_later_step_repairs() {
    type Break = fn(&Fixture);
    let mut unknown_feature = member("upgrade", &["a", "b"], "1.1.0");
    unknown_feature["features"] = json!(["nope"]);
    let pins = member("upgrade", &["a", "b"], "1.1.0");
    let cases: Vec<(&str, Value, Break, &str, &[&str])> = vec![
        (
            "unknown version",
            member("upgrade", &["a", "b"], "1.9.9"),
            |f| f.skip_dry_runs(),
            "1.9.9",
            &["a"],
        ),
        (
            "the last command writes nothing",
            pins.clone(),
            |f| f.fail_add_for("b"),
            "the second add failed",
            &["a", "b"],
        ),
        (
            "unknown feature",
            unknown_feature,
            |f| f.skip_dry_runs(),
            "nope",
            &["a"],
        ),
        (
            "out of time",
            pins.clone(),
            |f| f.stop_add_for("a", || Err(Error::Failed("out of time".into()))),
            "out of time",
            &["a"],
        ),
        (
            "out of time after another wrote",
            pins.clone(),
            |f| f.stop_add_for("b", || Err(Error::Failed("out of time".into()))),
            "out of time",
            &["a", "b"],
        ),
        (
            "no exit code",
            pins,
            |f| {
                f.stop_add_for("a", || {
                    Ok(ProcessOutput {
                        status: None,
                        stdout: String::new(),
                        stderr: "killed".into(),
                    })
                })
            },
            "killed",
            &["a"],
        ),
    ];
    for (case, msg, arrange, text, ran) in cases {
        let mut f = Setup {
            a: PIN,
            b: PIN,
            ..Setup::default()
        }
        .build();
        let before = f.files();
        arrange(&f);
        let result = f.change(msg);
        assert!(error(&result).contains(text), "{case}: {result}");
        assert_eq!(f.added(), ran, "{case}");
        assert_eq!(f.files(), before, "{case}");
        assert_eq!(result["unchanged"], true, "{case}");
    }
}

#[test]
fn real_cargo_updates_another_pin_after_a_review() {
    let both_kinds = "sample = '=1.0.0'\n[dev-dependencies]\nsample = '=1.0.0'\n";
    let detailed = "[dev-dependencies]\nsample = { version = '=1.0.0', default-features = false, features = ['extra'] }\n";
    let mut early = member("upgrade", &["a"], "1.2.0-beta.1");
    early["name"] = json!("early");
    for (case, a, b, msg, summary, (path, section, requirement)) in [
        (
            "another member",
            PIN,
            PIN,
            member("upgrade", &["a"], "1.1.0"),
            "Also updates sample in b (dependencies) from =1.0.0 to =1.1.0.",
            ("b/Cargo.toml", "dependencies", "=1.1.0"),
        ),
        (
            "the chosen one admits the version",
            "sample = '1.0'\n",
            PIN,
            member("update", &["a"], "1.1.0"),
            "Also updates sample in b (dependencies) from =1.0.0 to =1.1.0.",
            ("b/Cargo.toml", "dependencies", "=1.1.0"),
        ),
        (
            "another kind of the same member",
            both_kinds,
            "",
            member("update", &["a"], "1.1.0"),
            "Also updates sample in a (dev-dependencies) from =1.0.0 to =1.1.0.",
            ("a/Cargo.toml", "dev-dependencies", "=1.1.0"),
        ),
        (
            "another kind of another member",
            PIN,
            detailed,
            member("upgrade", &["a"], "1.1.0"),
            "Also updates sample in b (dev-dependencies) from =1.0.0 to =1.1.0.",
            ("b/Cargo.toml", "dev-dependencies", "=1.1.0"),
        ),
        (
            "pre-release",
            "early = '1.0'\n",
            "early = '1.0'\n",
            early,
            "Also updates early in b (dependencies) from ^1.0 to 1.2.0-beta.1.",
            ("b/Cargo.toml", "dependencies", "1.2.0-beta.1"),
        ),
    ] {
        let mut f = Setup {
            a,
            b,
            ..Setup::default()
        }
        .build();
        let before = f.files();
        let name = msg["name"].as_str().unwrap().to_owned();
        let version = msg["version"].as_str().unwrap().to_owned();
        let plan = preview(&f.host, &mut f.panel, msg.clone()).unwrap();
        assert_eq!(plan["summary"], summary, "{case}");
        assert_eq!(plan["quick"], false, "{case}");
        let unconfirmed = json!({"op":"apply","token":plan["token"]});
        assert_eq!(
            call(&f.host, &mut f.panel, unconfirmed).unwrap_err(),
            "Confirm this change in the review first."
        );
        assert_eq!(f.files(), before, "{case}");

        let result = f.change(msg);
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(f.requirement(path, section, &name), requirement, "{case}");
        assert_eq!(f.versions(&name), [version.as_str()], "{case}");
        let whose = if path == "a/Cargo.toml" {
            "a (dev-dependencies)"
        } else {
            "b"
        };
        let moves = format!("Also moved {name} to {version} in {whose}.");
        assert_eq!(result["moves"], moves, "{case}");
        if b == detailed {
            let text = disk(&f.host, path);
            assert!(text.contains("default-features = false"), "{text}");
            assert!(text.contains("features = [\"extra\"]"), "{text}");
        }
    }
}

#[test]
fn real_cargo_names_a_pin_it_leaves_alone() {
    for (case, shared, b, requirement, file) in [
        ("inherited", PIN, INHERIT, "=1.0.0", "the root Cargo.toml"),
        (
            "for one target",
            "",
            "[target.'cfg(all())'.dependencies]\nsample = '=1.0.0'\n",
            "=1.0.0",
            "b/Cargo.toml",
        ),
        (
            "renamed",
            "",
            "other = { package = 'sample', version = '~1.0.0' }\n",
            "~1.0.0",
            "b/Cargo.toml",
        ),
    ] {
        for action in ["update", "upgrade"] {
            let mut f = Setup {
                shared,
                a: PIN,
                b,
                ..Setup::default()
            }
            .build();
            let before = f.files();
            let msg = member(action, &["a"], "1.1.0");
            let plan = preview(&f.host, &mut f.panel, msg.clone()).unwrap();
            assert_eq!(
                plan["summary"],
                format!(
                    "sample in b (dependencies) requires {requirement} and stays as it is. If Cargo refuses this update, change it in {file}."
                ),
                "{case}"
            );
            assert_eq!(plan["quick"], false, "{case}");
            let result = f.change(msg);
            assert!(error(&result).contains("sample"), "{case}: {result}");
            assert_eq!(result["unchanged"], true, "{case}");
            assert_eq!(f.files(), before, "{case}");
        }
    }
}

#[test]
fn real_cargo_restores_a_pin_nobody_selected() {
    let mut f = Setup {
        a: PIN,
        b: PIN,
        c: PIN,
        ..Setup::default()
    }
    .build();
    let before = f.files();
    let failure = || {
        Ok(ProcessOutput {
            status: Some(101),
            stdout: String::new(),
            stderr: "the last add failed".into(),
        })
    };
    f.stop_add_for("c", failure);
    let result = f.change(member("upgrade", &["a"], "1.1.0"));
    assert_eq!(error(&result), "the last add failed");
    assert_eq!(f.added(), ["a", "b", "c"]);
    assert_eq!(f.files(), before);
}

#[test]
fn real_cargo_reviews_only_entries_that_stand_in_the_way() {
    for (case, shared_req, a, b, msg, says) in [
        // Another line is another copy of the crate.
        (
            "another line",
            "",
            "sample = '1.0'\n",
            "sample = '=2.0.0'\n",
            member("upgrade", &["a"], "1.1.0"),
            "",
        ),
        (
            "a direct install",
            "sample = '1.0'\n",
            PIN,
            "",
            member("add", &["b"], "1.1.0"),
            "stays as it is",
        ),
        (
            "a workspace update",
            "sample = '=1.0.0'\n",
            INHERIT,
            PIN,
            shared("1.1.0"),
            "Also updates",
        ),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            b,
            ..Setup::default()
        }
        .build();
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        let summary = plan["summary"].as_str().unwrap();
        for text in ["Also updates", "stays as it is"] {
            assert_eq!(summary.contains(text), says == text, "{case}: {summary}");
        }
        assert_eq!(plan["quick"], says.is_empty(), "{case}");
    }
}

/// A change of `members` with feature choices. An empty version keeps the installed one.
fn choose(
    action: &str,
    members: &[&str],
    version: &str,
    features: &[&str],
    defaults: Option<bool>,
) -> Value {
    let mut msg = member(action, members, version);
    msg["features"] = json!(features);
    if let Some(on) = defaults {
        msg["defaults"] = json!(on);
    }
    msg
}

#[test]
fn real_cargo_keeps_the_feature_choices_of_an_inherited_entry() {
    let plain = "sample = '1.0'\n";
    let bare = "sample = { version = '1.0', default-features = false }\n";
    for (case, shared, b, msg, features, defaults, version) in [
        (
            "a version and a feature it brings",
            plain,
            "sample = { workspace = true, features = ['extra'] }\n",
            choose("update", &["b"], "1.1.0", &["late"], None),
            vec!["extra", "late"],
            None,
            "1.1.0",
        ),
        (
            "a feature alone",
            plain,
            INHERIT,
            choose("add", &["b"], "", &["extra"], None),
            vec!["extra"],
            None,
            "1.0.0",
        ),
        (
            "a feature alone, in a table",
            plain,
            "[dependencies.sample]\nworkspace = true\nfeatures = ['std']\n",
            choose("add", &["b"], "", &["std", "extra"], Some(true)),
            vec!["std", "extra"],
            None,
            "1.0.0",
        ),
        (
            "default features on",
            bare,
            INHERIT,
            choose("add", &["b"], "", &[], Some(true)),
            vec![],
            Some(true),
            "1.0.0",
        ),
        (
            "default features on with a version",
            bare,
            "sample = { workspace = true, default-features = false }\n",
            choose("update", &["b"], "1.1.0", &[], Some(true)),
            vec![],
            Some(true),
            "1.1.0",
        ),
    ] {
        let mut f = Setup {
            shared,
            b,
            ..Setup::default()
        }
        .build();
        let root = disk(&f.host, ROOT);
        let plan = preview(&f.host, &mut f.panel, msg.clone()).unwrap();
        assert_eq!(plan["quick"], true, "{case}: {plan}");
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{case}: {result}");
        assert!(f.inherits("b"), "{case}");
        let (found, on) = f.choices("b");
        assert_eq!((found, on), (words(&features), defaults), "{case}");
        assert_eq!(f.locked(), [version], "{case}");
        assert_eq!(disk(&f.host, ROOT), root, "{case}");
    }

    // The workspace declaration gives it this feature already.
    let mut f = Setup {
        shared: "sample = { version = '1.0', features = ['extra'] }\n",
        b: INHERIT,
        ..Setup::default()
    }
    .build();
    let msg = choose("update", &["b"], "1.1.0", &["extra"], Some(true));
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["files"], json!({}));
}

#[test]
fn real_cargo_changes_own_and_inherited_entries_together() {
    let bare = "sample = { version = '1.0', default-features = false }\n";
    for (own, requirement) in [
        ("sample = '1.0'\n", "1.1.0"),
        (PIN, "=1.1.0"),
        ("sample = '~1.0.0'\n", "~1.1.0"),
        (bare, "1.1.0"),
    ] {
        for (a, b, names) in [(own, INHERIT, ["a", "b"]), (INHERIT, own, ["b", "a"])] {
            for action in ["update", "upgrade"] {
                let mut f = Setup {
                    shared: "sample = '1.0'\n",
                    a,
                    b,
                    ..Setup::default()
                }
                .build();
                let root = disk(&f.host, ROOT);
                let result = f.change(choose(action, &["a", "b"], "1.1.0", &["late"], None));
                assert!(result["error"].is_null(), "{own} {action}: {result}");
                let [own_member, inheritor] = names;
                let path = format!("{own_member}/Cargo.toml");
                let found = f.requirement(&path, "dependencies", "sample");
                assert_eq!(found, requirement, "{own} {action}");
                let off = (own == bare).then_some(false);
                assert_eq!(f.choices(own_member), (words(&["late"]), off), "{action}");
                assert_eq!(f.choices(inheritor), (words(&["late"]), None), "{action}");
                assert!(f.inherits(inheritor), "{own} {action}");
                assert_eq!(f.locked(), ["1.1.0"], "{own} {action}");
                assert_eq!(disk(&f.host, ROOT), root);
            }
        }
    }

    // The shared requirement admits both lines, so the lockfile would keep the old one.
    for (a, b) in [("sample = '1.0'\n", INHERIT), (INHERIT, "sample = '1.0'\n")] {
        let mut f = Setup {
            shared: "sample = '1'\n",
            a,
            b,
            ..Setup::default()
        }
        .build();
        let root = disk(&f.host, ROOT).replace("sample = '1'", "sample = '>=1'");
        f.host.add_file(ROOT, &root);
        let result = f.change(member("upgrade", &["a", "b"], "2.0.0"));
        assert!(result["error"].is_null(), "{result}");
        assert_eq!(f.locked(), ["2.0.0"]);
    }
}

#[test]
fn real_cargo_restores_a_feature_choice_it_refuses() {
    for (case, lock, msg) in [
        (
            "unknown feature",
            "1.0.0",
            choose("add", &["b"], "", &["nope"], None),
        ),
        (
            "unknown feature with a version",
            "1.0.0",
            choose("update", &["b"], "1.1.0", &["nope"], None),
        ),
        (
            "a feature the installed version lacks",
            "1.0.0",
            choose("add", &["b"], "", &["late"], None),
        ),
        (
            "a feature the chosen version lacks",
            "1.1.0",
            choose("update", &["b"], "1.0.0", &["late"], None),
        ),
    ] {
        let mut f = Setup {
            shared: "sample = '1.0'\n",
            b: INHERIT,
            lock,
            ..Setup::default()
        }
        .build();
        let before = f.files();
        let result = f.change(msg);
        assert!(!error(&result).is_empty(), "{case}");
        assert_eq!(f.files(), before, "{case}");
    }
}

#[test]
fn an_inherited_entry_cannot_turn_default_features_off() {
    let mut f = Setup {
        shared: "sample = '1.0'\n",
        b: INHERIT,
        ..Setup::default()
    }
    .build();
    let before = f.files();
    for (action, version) in [("add", ""), ("update", "1.1.0")] {
        let msg = choose(action, &["b"], version, &["extra"], Some(false));
        assert_eq!(
            preview(&f.host, &mut f.panel, msg).unwrap_err(),
            "b inherits sample, so its default features cannot be turned off there. Change the workspace declaration, or select only members with their own version."
        );
    }
    assert_eq!(f.files(), before);
}

#[test]
fn only_a_feature_choice_of_an_inherited_entry_needs_write_access() {
    let mut f = Setup {
        shared: "sample = '1.0'\n",
        b: INHERIT,
        write: false,
        ..Setup::default()
    }
    .build();
    let result = f.change(choose("add", &["b"], "", &["extra"], None));
    assert!(error(&result).contains("project.write"), "{result}");
    let result = f.change(choose("update", &["b"], "1.1.0", &[], None));
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.locked(), ["1.1.0"]);
}

#[test]
fn an_own_entry_gets_a_default_features_flag_only_when_it_changes() {
    let off = "sample = { version = '1.0', default-features = false }\n";
    for (a, defaults, flag) in [
        ("sample = '1.0'\n", None, None),
        ("sample = '1.0'\n", Some(true), None),
        (
            "sample = '1.0'\n",
            Some(false),
            Some("--no-default-features"),
        ),
        (off, None, None),
        (off, Some(false), None),
        (off, Some(true), Some("--default-features")),
    ] {
        let mut f = Setup {
            a,
            ..Setup::default()
        }
        .build();
        let msg = choose("upgrade", &["a"], "1.1.0", &[], defaults);
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        let commands = plan["preview"].as_str().unwrap();
        let mut found = commands
            .split_whitespace()
            .filter(|word| word.ends_with("default-features"));
        assert_eq!(found.next(), flag, "{a} {defaults:?}: {commands}");
    }
}

#[test]
fn undo_is_not_offered_for_a_new_lockfile() {
    let mut f = Setup {
        shared: "sample = '1.0'\n",
        a: INHERIT,
        mock_lock: false,
        ..Setup::default()
    }
    .build();
    f.after(|host, args| {
        if args[0] == "tree" {
            host.add_file(LOCK, "version = 4\n");
        }
    });
    let msg = json!({"action":"remove","destination":"root","name":"sample","members":[],"kind":"normal"});
    let result = f.change(msg);
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(
        result["undo"],
        "Undo is not offered: this change created Cargo.lock."
    );
}

/// How a workspace comes to have no dependency graph, or keeps it.
#[derive(Debug, Clone, Copy)]
enum Graph {
    There,
    Refused,
    /// A dependency that Cargo.lock does not have yet.
    Outdated,
}

#[test]
fn real_cargo_leaves_entries_on_another_line_alone() {
    for graph in [Graph::There, Graph::Refused, Graph::Outdated] {
        for (dev, version, quick, locked) in [
            ("2", "1.1.0", true, ["1.1.0", "2.1.0"]),
            ("2", "2.0.0", false, ["1.0.0", "2.0.0"]),
            ("=2.0.0", "1.1.0", true, ["1.1.0", "2.0.0"]),
        ] {
            let case = format!("{graph:?} {dev} {version}");
            let b = if dev == "2" {
                "sample = '1'\n[dev-dependencies]\nsample = '2'\n"
            } else {
                "sample = '1'\n[dev-dependencies]\nsample = '=2.0.0'\n"
            };
            let mut f = Setup {
                a: "sample = '1.0'\n",
                b,
                ..Setup::default()
            }
            .build();
            match graph {
                Graph::There => {}
                Graph::Refused => f.without_graph(),
                Graph::Outdated => f.append("a/Cargo.toml", "early = '1.0'\n"),
            }
            let listed = call(&f.host, &mut f.panel, json!({"op":"workspace"})).unwrap();
            let listed = listed["deps"].as_array().unwrap().iter();
            let versions: Vec<_> = listed
                .filter(|d| d["member"] == "b")
                .map(|d| d["version"].as_str().unwrap())
                .collect();
            let installed = if dev == "2" { "2.1.0" } else { "2.0.0" };
            assert_eq!(versions, ["1.0.0", installed], "{case}");
            let msg = member("upgrade", &["a"], version);
            let plan = preview(&f.host, &mut f.panel, msg).unwrap();
            assert_eq!(plan["quick"], quick, "{case}: {plan}");
            assert_eq!(
                plan["summary"],
                format!("Also moves sample to {version} in b."),
                "{case}"
            );
            let result = apply(&f.host, &mut f.panel, &plan).unwrap();
            assert!(result["error"].is_null(), "{case}: {result}");
            assert!(disk(&f.host, "b/Cargo.toml").ends_with(b), "{case}");
            assert_eq!(f.locked(), locked, "{case}");
        }
    }
}

#[test]
fn real_cargo_sees_an_optional_entry_that_is_off() {
    for (req, quick, summary, after) in [
        ("1.0", true, "Also moves sample to 1.1.0 in b.", "1.0"),
        (
            "=1.0.0",
            false,
            "Also updates sample in b (dependencies) from =1.0.0 to =1.1.0.",
            "=1.1.0",
        ),
    ] {
        let b = match req {
            "1.0" => "sample = { version = '1.0', optional = true }\n",
            _ => "sample = { version = '=1.0.0', optional = true }\n",
        };
        let mut f = Setup {
            a: "sample = '1.0'\n",
            b,
            ..Setup::default()
        }
        .build();
        let msg = member("upgrade", &["a"], "1.1.0");
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(plan["quick"], quick, "{plan}");
        assert_eq!(plan["summary"], summary);
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{result}");
        assert_eq!(
            f.requirement("b/Cargo.toml", "dependencies", "sample"),
            after
        );
        assert!(disk(&f.host, "b/Cargo.toml").contains("optional = true"));
        assert_eq!(f.locked(), ["1.1.0"]);
    }
}

#[test]
fn real_cargo_reviews_a_change_beside_an_entry_of_unknown_version() {
    let plain = "sample = '1.0'\n";
    /// The case, the entry of `b`, an edit after Cargo.lock was written, the
    /// summary, the locked versions and the footer.
    type Case<'a> = (
        &'a str,
        &'a str,
        fn(&Fixture),
        &'a str,
        &'a [&'a str],
        &'a str,
    );
    let edits: [Case; 2] = [
        (
            "another line",
            "[dev-dependencies]\nsample = '1'\n",
            |f| {
                let text = disk(&f.host, "b/Cargo.toml").replace("'1'", "'2'");
                f.host.add_file("b/Cargo.toml", &text);
            },
            "sample in b (dev-dependencies) requires ^2, but its installed version is not known. Cargo may change it too.",
            &["1.1.0", "2.1.0"],
            // Cargo.lock still had the version from before the edit, which the
            // entry does not admit. So its own old version is not known.
            "Cargo may have moved sample in b.",
        ),
        (
            "not in the lockfile yet",
            "",
            |f| f.append("b/Cargo.toml", "sample = '1'\n"),
            "sample in b (dependencies) requires ^1, but its installed version is not known. Cargo may change it too.",
            &["1.1.0"],
            "Cargo may have moved sample in b.",
        ),
    ];
    for (case, b, edit, summary, locked, moves) in edits {
        let mut f = Setup {
            a: plain,
            b,
            ..Setup::default()
        }
        .build();
        edit(&f);
        let manifest = disk(&f.host, "b/Cargo.toml");
        let msg = member("upgrade", &["a"], "1.1.0");
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(plan["quick"], false, "{case}: {plan}");
        assert_eq!(plan["summary"], summary, "{case}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(result["moves"], moves, "{case}");
        assert_eq!(disk(&f.host, "b/Cargo.toml"), manifest, "{case}");
        assert_eq!(f.locked(), locked, "{case}");
    }
}

fn inherit(members: &[&str], version: &str) -> Value {
    json!({"action":"add","destination":"workspace","name":"sample","members":members,"kind":"normal","version":version})
}

#[test]
fn real_cargo_names_an_entry_that_blocks_and_leaves_it() {
    let update = "Change the workspace requirement of sample from =1.0.0 to =1.1.0 and update Cargo.lock for a. ";
    let target = "[target.'cfg(all())'.dependencies]\nsample = '=1.0.0'\n";
    let renamed = "other = { package = 'sample', version = '=1.0.0' }\n";
    let two_keys = "sample = '=1.0.0'\nother = { package = 'sample', version = '=1.0.0' }\n";
    let add = || member("add", &["b"], "1.1.0");
    // The file to change, and the last word of the sentence about it.
    for (case, shared_req, a, b, msg, start, blocker, requirement, what, file) in [
        (
            "for one target",
            PIN,
            INHERIT,
            target,
            shared("1.1.0"),
            update,
            "b",
            "=1.0.0",
            "update",
            "b/Cargo.toml",
        ),
        (
            "renamed",
            PIN,
            INHERIT,
            renamed,
            shared("1.1.0"),
            update,
            "b",
            "=1.0.0",
            "update",
            "b/Cargo.toml",
        ),
        (
            "inherited under another key",
            two_keys,
            INHERIT,
            "other.workspace = true\n",
            shared("1.1.0"),
            update,
            "b",
            "=1.0.0",
            "update",
            "the root Cargo.toml",
        ),
        (
            "an install",
            "",
            PIN,
            "",
            add(),
            "",
            "a",
            "=1.0.0",
            "install",
            "a/Cargo.toml",
        ),
        (
            "an install beside a declaration",
            "sample = '1.0'\n",
            PIN,
            "",
            add(),
            "Install directly in b. ",
            "a",
            "=1.0.0",
            "install",
            "a/Cargo.toml",
        ),
        (
            "a new declaration",
            "",
            PIN,
            "",
            inherit(&["b"], "1.1.0"),
            "Inherit from workspace in b. ",
            "a",
            "=1.0.0",
            "install",
            "a/Cargo.toml",
        ),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            b,
            ..Setup::default()
        }
        .build();
        let before = f.files();
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(
            plan["summary"],
            format!(
                "{start}sample in {blocker} (dependencies) requires {requirement} and stays as it is. If Cargo refuses this {what}, change it in {file}."
            ),
            "{case}"
        );
        assert_eq!(plan["quick"], false, "{case}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(error(&result).contains("sample"), "{case}: {result}");
        assert_eq!(f.files(), before, "{case}");
    }
}

#[test]
fn real_cargo_lets_an_install_move_a_range_that_blocks_it() {
    let range = "sample = '>=1.1, <3'\n";
    let mut f = Setup {
        a: range,
        ..Setup::default()
    }
    .build();
    f.cargo(&["update", "-p", "sample", "--precise", "1.1.0"]);
    let msg = member("add", &["b"], "1.0.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], false);
    assert_eq!(
        plan["summary"],
        "sample in a (dependencies) requires >=1.1, <3 and stays as it is. If Cargo refuses this install, change it in a/Cargo.toml."
    );
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert!(disk(&f.host, "a/Cargo.toml").ends_with(range));
    assert_eq!(f.locked(), ["1.0.0", "2.1.0"]);
}

#[test]
fn real_cargo_refuses_an_update_across_lines_that_another_entry_blocks() {
    let views = |version: &'static str| [shared(version), member("upgrade", &["a"], version)];
    for (b, c, edge, version) in [
        ("sample = '2'\n", "", "", "1.1.0"),
        (
            "sample = '1.0'\n",
            "sample = '2.0'\n",
            "sample 1.2.0",
            "2.1.0",
        ),
        ("sample = '1.0'\n", "sample = '2.0'\n", "", "1.2.0"),
    ] {
        for msg in views(version) {
            let mut f = Setup {
                shared: RANGE,
                a: INHERIT,
                b,
                c,
                lock: "1.2.0",
                ..Setup::default()
            }
            .build();
            if !edge.is_empty() {
                // Cargo keeps a member on the version its lockfile names.
                let lock = disk(&f.host, LOCK).replacen("sample 2.1.0", edge, 1);
                f.host.add_file(LOCK, &lock);
            }
            let before = f.files();
            let refused = preview(&f.host, &mut f.panel, msg).unwrap_err();
            assert!(refused.contains("sample"), "{version}: {refused}");
            assert_eq!(f.files(), before, "{version}");
        }
    }
}

#[test]
fn real_cargo_names_every_member_that_changes_line() {
    let own = "sample = '1.0'\n";
    let any = "sample = '>=1'\n";
    for (case, b, c, msg, summary, moves) in [
        (
            "the workspace",
            INHERIT,
            "",
            shared("2.0.0"),
            "Update Cargo.lock for a, b.",
            "Also moved sample to 2.0.0 in a, b.",
        ),
        (
            "one member",
            INHERIT,
            "",
            member("upgrade", &["a"], "2.0.0"),
            "Cargo may also move sample in b.",
            "Also moved sample to 2.0.0 in b.",
        ),
        (
            "own and inherited",
            own,
            any,
            member("upgrade", &["a", "b"], "2.0.0"),
            "Cargo may also move sample in c.",
            "Also moved sample to 2.0.0 in c.",
        ),
    ] {
        let mut f = Setup {
            shared: RANGE,
            a: INHERIT,
            b,
            c,
            ..Setup::default()
        }
        .build();
        f.cargo(&["update", "-p", "sample@2.1.0", "--precise", "1.0.0"]);
        assert_eq!(f.locked(), ["1.0.0"], "{case}");
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(plan["summary"], summary, "{case}");
        assert_eq!(plan["quick"], false, "{case}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(result["moves"], moves, "{case}");
        assert_eq!(f.locked(), ["2.0.0"], "{case}");
    }
}

#[test]
fn real_cargo_may_keep_a_range_on_another_version() {
    let mut f = Setup {
        a: RANGE,
        b: "sample = '2'\n",
        c: "sample = '1.0'\n",
        ..Setup::default()
    }
    .build();
    let msg = member("upgrade", &["b"], "2.0.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["summary"], "Cargo may also move sample in a.");
    assert_eq!(plan["quick"], false);
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(result["moves"], "Also moved sample to 1.0.0 in a.");
    assert_eq!(f.locked(), ["1.0.0", "2.0.0"]);
}

#[test]
fn real_cargo_names_the_other_section_of_a_selected_member() {
    let mut f = Setup {
        a: "sample = '1.0'\n[dev-dependencies]\nsample = '1.0'\n",
        ..Setup::default()
    }
    .build();
    let msg = member("upgrade", &["a"], "1.1.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    let moves = "Also moves sample to 1.1.0 in a (dev-dependencies).";
    assert_eq!(plan["summary"], moves);
    assert_eq!(plan["quick"], true);
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    let moved = "Also moved sample to 1.1.0 in a (dev-dependencies).";
    assert_eq!(result["moves"], moved);
    assert_eq!(
        f.requirement("a/Cargo.toml", "dev-dependencies", "sample"),
        "1.0"
    );
    assert_eq!(f.locked(), ["1.1.0"]);
}

#[test]
fn real_cargo_installs_the_chosen_version_or_fails() {
    for (case, b, c, lock, version, outcome) in [
        // Cargo first gives `a` the version of `b`, which then moves too.
        (
            "beside an older line",
            "sample = '1.0'\n",
            "",
            "1.2.0",
            "1.1.0",
            Ok(&["1.1.0"][..]),
        ),
        (
            "no longer on its line",
            "sample = '1.0'\n",
            "",
            "1.2.0",
            "2.0.0",
            Err("Cargo locked no sample version compatible with 2.0.0."),
        ),
        ("alone", "", "", "1.0.0", "2.0.0", Ok(&["2.0.0"])),
        // Another member has the version, which says nothing about `a`.
        (
            "only another member has it",
            "sample = '1.0'\n",
            "sample = '2.0'\n",
            "1.0.0",
            "2.1.0",
            Err("Cargo kept sample 1.0.0 for a, not 2.1.0."),
        ),
    ] {
        for msg in [shared(version), member("upgrade", &["a"], version)] {
            let mut f = Setup {
                shared: RANGE,
                a: INHERIT,
                b,
                c,
                lock,
                ..Setup::default()
            }
            .build();
            let before = f.files();
            let result = f.change(msg);
            match outcome {
                Ok(locked) => {
                    assert!(result["error"].is_null(), "{case}: {result}");
                    assert_eq!(f.locked(), locked, "{case}");
                }
                Err(reason) => {
                    assert_eq!(error(&result), reason, "{case}");
                    assert_eq!(result["moves"], "", "{case}");
                    assert_eq!(f.files(), before, "{case}");
                }
            }
        }
    }
}

#[test]
fn real_cargo_tells_the_sections_of_a_member_apart() {
    for (shared, a) in [
        (
            "",
            "sample = '>=1.0, <3'\n[dev-dependencies]\nsample = '1.0'\n",
        ),
        (
            RANGE,
            "sample.workspace = true\n[dev-dependencies]\nsample = '1.0'\n",
        ),
    ] {
        for version in ["2.0.0", "1.1.0"] {
            let mut f = Setup {
                shared,
                a,
                ..Setup::default()
            }
            .build();
            assert_eq!(f.locked(), ["1.0.0", "2.1.0"]);
            let before = f.files();
            let msg = member("upgrade", &["a"], version);
            // Cargo cannot tell which of the two an inherited entry has, and refuses.
            let Ok(plan) = preview(&f.host, &mut f.panel, msg) else {
                assert_eq!(f.files(), before, "{a} {version}");
                assert!(!shared.is_empty(), "{version}");
                continue;
            };
            let result = apply(&f.host, &mut f.panel, &plan).unwrap();
            if result["error"].is_null() {
                let expected = match version {
                    "2.0.0" => &["1.0.0", "2.0.0"][..],
                    _ => &["1.1.0"],
                };
                assert_eq!(f.locked(), expected, "{a} {version}");
            } else {
                assert_eq!(f.files(), before, "{a} {version}: {result}");
            }
        }
    }
}

#[test]
fn real_cargo_promises_no_version_for_other_changes() {
    let mut features = member("add", &["a"], "");
    features["features"] = json!(["extra"]);
    for msg in [inherit(&["c"], "1.1.0"), features] {
        let mut f = Setup {
            shared: RANGE,
            a: INHERIT,
            b: "sample = '1.0'\n",
            c: "early = '1.0'\n",
            ..Setup::default()
        }
        .build();
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{result}");
    }
}

#[test]
fn real_cargo_updates_a_blocking_pin_with_the_workspace() {
    let dev = "[dev-dependencies]\nsample = '=1.0.0'\n";
    let options =
        "sample = { version = '=1.0.0', default-features = false, features = ['extra'] }\n";
    let changed = |from: &str, to: &str, members: &str| {
        format!(
            "Change the workspace requirement of sample from {from} to {to} and update Cargo.lock for {members}. "
        )
    };
    for (case, shared_req, b, c, start, updates, after, root) in [
        (
            "exact",
            "=1.0.0",
            PIN,
            "",
            changed("=1.0.0", "=1.1.0", "a"),
            &[("b", "dependencies", "=1.0.0")][..],
            "=1.1.0",
            "=1.1.0",
        ),
        (
            "tilde",
            "~1.0.0",
            "sample = '~1.0.0'\n",
            "",
            changed("~1.0.0", "~1.1.0", "a"),
            &[("b", "dependencies", "~1.0.0")],
            "~1.1.0",
            "~1.1.0",
        ),
        (
            "a range",
            "=1.0.0",
            "sample = '>=0.9, <1.1'\n",
            "",
            changed("=1.0.0", "=1.1.0", "a"),
            &[("b", "dependencies", ">=0.9, <1.1")],
            "1.1.0",
            "=1.1.0",
        ),
        (
            "another section",
            "=1.0.0",
            dev,
            "",
            changed("=1.0.0", "=1.1.0", "a"),
            &[("b", "dev-dependencies", "=1.0.0")],
            "=1.1.0",
            "=1.1.0",
        ),
        (
            "two members",
            "=1.0.0",
            PIN,
            PIN,
            changed("=1.0.0", "=1.1.0", "a"),
            &[
                ("b", "dependencies", "=1.0.0"),
                ("c", "dependencies", "=1.0.0"),
            ],
            "=1.1.0",
            "=1.1.0",
        ),
        (
            "no new shared requirement",
            "1.0",
            options,
            "",
            "Update Cargo.lock for a. ".into(),
            &[("b", "dependencies", "=1.0.0")],
            "=1.1.0",
            "1.0",
        ),
    ] {
        let declaration: &'static str = match shared_req {
            "=1.0.0" => PIN,
            "~1.0.0" => "sample = '~1.0.0'\n",
            _ => "sample = '1.0'\n",
        };
        let mut f = Setup {
            shared: declaration,
            a: INHERIT,
            b,
            c,
            ..Setup::default()
        }
        .build();
        let before = f.files();
        let plan = preview(&f.host, &mut f.panel, shared("1.1.0")).unwrap();
        let updates_text: Vec<_> = updates
            .iter()
            .map(|(member, section, from)| {
                format!("Also updates sample in {member} ({section}) from {from} to {after}.")
            })
            .collect();
        assert_eq!(plan["summary"], start + &updates_text.join(" "), "{case}");
        assert_eq!(plan["quick"], false, "{case}");
        let unconfirmed = json!({"op":"apply","token":plan["token"]});
        call(&f.host, &mut f.panel, unconfirmed).unwrap_err();
        assert_eq!(f.files(), before, "{case}");

        let plan = preview(&f.host, &mut f.panel, shared("1.1.0")).unwrap();
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{case}: {result}");
        for (member, section, _) in updates {
            let path = format!("{member}/Cargo.toml");
            assert_eq!(f.requirement(&path, section, "sample"), after, "{case}");
        }
        if b == options {
            assert_eq!(f.choices("b"), (vec!["extra".into()], Some(false)));
        }
        let doc = workspace::parse(&disk(&f.host, ROOT)).unwrap();
        assert_eq!(
            doc["workspace"]["dependencies"]["sample"].as_str(),
            Some(root),
            "{case}"
        );
        assert!(f.inherits("a"), "{case}");
        assert_eq!(f.locked(), ["1.1.0"], "{case}");

        let undone = call(&f.host, &mut f.panel, json!({"op":"undo"})).unwrap();
        assert_eq!(undone["undone"], true, "{case}");
        assert_eq!(f.files(), before, "{case}");
    }
}

#[test]
fn real_cargo_restores_the_root_and_the_pins_it_updated() {
    let mut f = Setup {
        shared: PIN,
        a: INHERIT,
        b: PIN,
        c: PIN,
        ..Setup::default()
    }
    .build();
    let before = f.files();
    f.fail_add_for("c");
    let result = f.change(shared("1.1.0"));
    assert_eq!(error(&result), "the second add failed");
    assert_eq!(result["unchanged"], true);
    assert_eq!(f.files(), before);
}

#[test]
fn real_cargo_leaves_the_shared_pin_to_the_workspace() {
    let mut f = Setup {
        shared: PIN,
        a: INHERIT,
        b: PIN,
        ..Setup::default()
    }
    .build();
    let before = f.files();
    let result = f.change(member("upgrade", &["b"], "1.1.0"));
    assert!(error(&result).contains("sample"), "{result}");
    assert_eq!(f.files(), before);
    let msg = member("upgrade", &["a"], "1.1.0");
    let refused = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(refused["sharedRequirement"], true);
    let msg = member("upgrade", &["a", "b"], "1.1.0");
    let refused = preview(&f.host, &mut f.panel, msg).unwrap_err();
    assert!(refused.contains("Select only one of the two groups"));
    // The workspace change that the reply asks for.
    let result = f.change(shared("1.1.0"));
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.locked(), ["1.1.0"]);
}

#[test]
fn real_cargo_installs_a_patched_version() {
    let two = "sample = '2.0'\n";
    let install = || member("add", &["b"], "1.1.0");
    for (case, shared_req, a, c, patched, msg, chosen, others) in [
        ("an install", "", "", "", "1.1.0", install(), "1.1.0", ""),
        (
            "an install beside a declaration",
            "sample = '1.0'\n",
            INHERIT,
            "",
            "1.1.0",
            install(),
            "1.1.0",
            "",
        ),
        (
            "a new declaration",
            "",
            "",
            "",
            "1.1.0",
            inherit(&["b"], "1.1.0"),
            "1.1.0",
            "",
        ),
        (
            "an own pin",
            "",
            PIN,
            "",
            "1.1.0",
            member("upgrade", &["a"], "1.1.0"),
            "1.1.0",
            "",
        ),
        (
            "a shared pin",
            PIN,
            INHERIT,
            "",
            "1.1.0",
            shared("1.1.0"),
            "1.1.0",
            "",
        ),
        (
            "a breaking update",
            "",
            "sample = '1.0'\n",
            "",
            "2.0.0",
            member("upgrade", &["a"], "2.0.0"),
            "2.0.0",
            "",
        ),
        // The other line comes from crates.io.
        (
            "an install beside another line",
            "",
            "",
            two,
            "1.1.0",
            install(),
            "1.1.0",
            "2.1.0",
        ),
        (
            "an own pin beside another line",
            "",
            PIN,
            two,
            "1.1.0",
            member("upgrade", &["a"], "1.1.0"),
            "1.1.0",
            "2.1.0",
        ),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            c,
            ..Setup::default()
        }
        .build();
        f.patch(patched);
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{case}: {result}");
        let mut expected = vec![chosen];
        expected.extend((!others.is_empty()).then_some(others));
        assert_eq!(f.locked(), expected, "{case}");
        let lock = workspace::parse(&disk(&f.host, LOCK)).unwrap();
        let mut packages = lock["package"].as_array_of_tables().unwrap().iter();
        let sample = packages.find(|p| {
            p["name"].as_str() == Some("sample") && p["version"].as_str() == Some(chosen)
        });
        assert!(sample.unwrap().get("source").is_none(), "{case}");
    }
}

#[test]
fn real_cargo_fails_when_a_patch_has_another_version() {
    let one = "sample = '1.0'\n";
    for (case, shared_req, a, b, c, patched, msg, reason) in [
        (
            "an own entry",
            "",
            one,
            "",
            "",
            "1.1.0",
            member("upgrade", &["a"], "1.0.0"),
            "Cargo kept sample 1.1.0 for a, not 1.0.0.",
        ),
        (
            "a shared one",
            one,
            INHERIT,
            "",
            "",
            "1.1.0",
            shared("1.2.0"),
            "Cargo kept sample 1.1.0 for a, not 1.2.0.",
        ),
        // `c` keeps the patched version, which says nothing about `a`.
        (
            "only another member has it",
            RANGE,
            INHERIT,
            one,
            "sample = '2.0'\n",
            "2.1.0",
            shared("2.1.0"),
            "Cargo kept sample 1.2.0 for a, not 2.1.0.",
        ),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            b,
            c,
            ..Setup::default()
        }
        .build();
        f.patch(patched);
        let before = f.files();
        let result = f.change(msg);
        assert_eq!(error(&result), reason, "{case}");
        assert_eq!(f.files(), before, "{case}");
    }
}

#[test]
fn real_cargo_updates_an_optional_entry_that_is_off_with_all() {
    let entry = "sample = { version = '1.0', optional = true }\n";
    let mut f = Setup {
        a: entry,
        ..Setup::default()
    }
    .build();
    let msg = json!({"action":"updateAll","scope":"a","specs":["sample@1.0.0"]});
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], false);
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.locked(), ["1.2.0"]);
    assert!(disk(&f.host, "a/Cargo.toml").ends_with(entry));
}

/// `b` has a `sample` from a folder, for its tests.
const FORK: &str = "[dev-dependencies]\nmine = { package = 'sample', path = '../mine' }\n";

fn update_all(specs: &[&str]) -> Value {
    json!({"action":"updateAll","scope":"","specs":specs})
}

/// Cargo.lock has the version from crates.io and from the folder.
#[test]
fn real_cargo_updates_beside_a_fork_at_the_same_version() {
    let own = "sample = '1.0'\n";
    let mut results = vec![];
    let mut expected = vec![];
    for (case, fork, shared_req, a, msg, after) in [
        (
            "the newest compatible one",
            "1.2.0",
            "",
            own,
            member("upgrade", &["a"], "1.1.0"),
            "1.1.0",
        ),
        (
            "the newest of the new line",
            "2.1.0",
            "",
            own,
            member("upgrade", &["a"], "2.0.0"),
            "2.0.0",
        ),
        (
            "the same for the workspace",
            "2.1.0",
            own,
            INHERIT,
            shared("2.0.0"),
            "2.0.0",
        ),
        (
            "the locked one",
            "1.0.0",
            own,
            INHERIT,
            shared("1.1.0"),
            "1.1.0",
        ),
        (
            "the locked one, from a member",
            "1.0.0",
            own,
            INHERIT,
            member("upgrade", &["a"], "1.1.0"),
            "1.1.0",
        ),
        (
            "update all",
            "1.0.0",
            "",
            own,
            update_all(&["sample@1.0.0"]),
            "1.2.0",
        ),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            b: FORK,
            fork,
            ..Setup::default()
        }
        .build();
        let applied = preview(&f.host, &mut f.panel, msg)
            .and_then(|plan| apply(&f.host, &mut f.panel, &plan));
        results.push((case, applied.map(|r| r["error"].clone()), f.locked()));
        let mut locked = vec![fork.to_owned(), after.to_owned()];
        locked.sort();
        expected.push((case, Ok(Value::Null), locked));
    }
    assert_eq!(results, expected);
}

#[test]
fn real_cargo_updates_a_range_beside_a_fork_at_the_version_left() {
    // With the pin of `c` the new requirement comes first, and then this command.
    for c in ["", PIN] {
        let mut f = Setup {
            shared: RANGE,
            a: INHERIT,
            b: FORK,
            c,
            fork: "2.1.0",
            ..Setup::default()
        }
        .build();
        let plan = preview(&f.host, &mut f.panel, shared("1.1.0")).unwrap();
        let command = format!("$ cargo update -p {REG}#sample@2.1.0 --precise 1.1.0");
        let shown = plan["preview"].as_str().unwrap();
        assert!(shown.contains(&command), "{c}: {shown}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{c}: {result}");
        assert_eq!(f.locked(), ["1.1.0", "2.1.0"], "{c}");
    }
}

/// A package from a patch has no crates.io name in Cargo's commands.
#[test]
fn real_cargo_names_a_patched_package_by_its_version() {
    for (case, shared_req, a, msg) in [
        (
            "update all",
            "",
            "sample = '1.0'\n",
            update_all(&["sample@1.1.0"]),
        ),
        (
            "an inherited one",
            "sample = '1.0'\n",
            INHERIT,
            choose("upgrade", &["a"], "1.1.0", &["std"], None),
        ),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            ..Setup::default()
        }
        .build();
        f.patch("1.1.0");
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(f.locked(), ["1.1.0"], "{case}");
    }
}

#[test]
fn real_cargo_tells_a_patch_from_a_git_entry_of_the_member() {
    for branch in ["main", "feat/x"] {
        let mut f = Setup {
            a: "sample = '1.0'\n",
            ..Setup::default()
        }
        .build();
        let url = repository(&f.disk.dir, &[(branch, "2.1.0")]);
        f.append(
            "a/Cargo.toml",
            &format!("[dev-dependencies]\nmine = {{ package = 'sample', git = '{url}', branch = '{branch}' }}\n"),
        );
        f.fetch();
        f.patch("2.0.0");
        let result = f.change(member("upgrade", &["a"], "2.0.0"));
        assert!(result["error"].is_null(), "{branch}: {result}");
        assert_eq!(f.locked(), ["2.0.0", "2.1.0"], "{branch}");
    }
}

/// The patch and the member's own source both fit, and nothing tells them apart.
#[test]
fn real_cargo_fails_when_a_patch_and_an_own_source_look_the_same() {
    let git = |url: &str, branch: &str| format!("{{ git = '{url}', branch = '{branch}' }}");
    let folder = "[dev-dependencies]\nmine = { package = 'sample', path = '../mine' }\n";
    for (case, own_git, patch_git) in [
        ("two branches of one repository", true, true),
        ("an own folder beside a Git patch", false, true),
        ("an own folder beside a folder patch", false, false),
    ] {
        let mut f = Setup {
            a: "sample = '1.0'\n",
            fork: "2.1.0",
            ..Setup::default()
        }
        .build();
        let url = repository(&f.disk.dir, &[("main", "2.1.0"), ("patch", "2.0.0")]);
        let own = if own_git {
            format!("[dev-dependencies.mine]\npackage = 'sample'\ngit = '{url}'\nbranch = 'main'\n")
        } else {
            folder.to_owned()
        };
        f.append("a/Cargo.toml", &own);
        if patch_git {
            let patch = git(&url, "patch");
            f.append(ROOT, &format!("[patch.crates-io]\nsample = {patch}\n"));
            f.fetch();
        } else {
            f.patch("2.0.0");
        }
        let before = f.files();
        let result = f.change(member("upgrade", &["a"], "2.0.0"));
        assert_eq!(
            error(&result),
            "Cargo.lock does not show which sample version a uses.",
            "{case}"
        );
        assert_eq!(f.files(), before, "{case}");
    }
}

/// `a` gets 1.1.0, and Cargo takes the entry of `b` to the newest version.
#[test]
fn real_cargo_reviews_a_change_beside_an_open_range() {
    let own = "sample = '1.0'\n";
    for b in [
        "sample = '>=1'\n",
        "sample = '*'\n",
        "sample = '>=1.0, <3'\n",
    ] {
        for (shared_req, a, msg) in [
            ("", own, member("upgrade", &["a"], "1.1.0")),
            ("", PIN, member("upgrade", &["a"], "1.1.0")),
            (PIN, INHERIT, shared("1.1.0")),
        ] {
            let mut f = Setup {
                shared: shared_req,
                a,
                b,
                ..Setup::default()
            }
            .build();
            f.cargo(&["update", "-p", "sample@2.1.0", "--precise", "1.0.0"]);
            assert_eq!(f.locked(), ["1.0.0"], "{a}{b}");
            let plan = preview(&f.host, &mut f.panel, msg).unwrap();
            assert_eq!(plan["quick"], false, "{a}{b}: {plan}");
            let moves = "Cargo may also move sample in b.";
            let summary = plan["summary"].as_str().unwrap();
            assert!(summary.ends_with(moves), "{plan}");
            let result = apply(&f.host, &mut f.panel, &plan).unwrap();
            assert!(result["error"].is_null(), "{a}{b}: {result}");
            // The footer of a workspace update names the inheriting members too.
            let mut moved = "Also moved sample to 2.1.0 in b.".to_owned();
            if a == INHERIT {
                moved.insert_str(0, "Also moved sample to 1.1.0 in a. ");
            }
            assert_eq!(result["moves"], moved, "{a}{b}");
            assert_eq!(f.locked(), ["1.1.0", "2.1.0"], "{a}{b}");
        }
    }
}

/// `b` lists a crates.io version and the folder's, and either fits its entry.
#[test]
fn real_cargo_reviews_a_change_beside_an_entry_with_a_fork() {
    let mut f = Setup {
        a: "sample = '1.0'\n",
        b: "sample = '1.0'\nmine = { package = 'sample', path = '../mine' }\n",
        fork: "1.2.0",
        ..Setup::default()
    }
    .build();
    assert_eq!(f.locked(), ["1.0.0", "1.2.0"]);
    let msg = member("upgrade", &["a"], "1.1.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], false, "{plan}");
    let summary = plan["summary"].as_str().unwrap();
    assert!(
        summary.contains("Cargo may also move sample in b."),
        "{plan}"
    );
}

/// The declaration admits both lines, and Cargo does not give `c` the version
/// that the other inheriting member has.
#[test]
fn real_cargo_reviews_inheriting_a_requirement_of_several_lines() {
    let mut f = Setup {
        shared: "sample = '0'\n",
        a: INHERIT,
        b: "sample = '0.7'\n",
        c: "early = '1.0'\n",
        ..Setup::default()
    }
    .build();
    assert_eq!(f.locked(), ["0.7.5", "0.8.0"]);
    let msg = json!({"action":"add","destination":"workspace","name":"sample","members":["c"],"kind":"normal","version":"0.8.0"});
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], false, "{plan}");
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.versions_of("a"), ["0.8.0"]);
    assert_eq!(f.versions_of("c"), ["0.7.5"]);
}

#[test]
fn real_cargo_moves_entries_on_one_line_at_once() {
    for (b, c, fork) in [
        ("sample = '1.*'\n", "", ""),
        ("sample = '>=1.0, <2'\n", "", ""),
        ("sample = '>=1, <1.3'\n", "", ""),
        ("sample = '1.0'\n", "", ""),
        ("sample = '1.0'\n", FORK, "2.0.0"),
    ] {
        let mut f = Setup {
            a: "sample = '1.0'\n",
            b,
            c,
            fork,
            ..Setup::default()
        }
        .build();
        let msg = member("upgrade", &["a"], "1.1.0");
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(plan["quick"], true, "{b}{c}: {plan}");
        assert_eq!(plan["summary"], "Also moves sample to 1.1.0 in b.");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{b}{c}: {result}");
        assert_eq!(result["moves"], "Also moved sample to 1.1.0 in b.");
        let mut locked = vec!["1.1.0"];
        locked.extend((!fork.is_empty()).then_some(fork));
        assert_eq!(f.locked(), locked, "{b}{c}");
    }
}

/// Only Cargo.lock shows this patch: it names no source for the package.
#[test]
fn real_cargo_reviews_an_update_of_a_package_that_is_not_from_crates_io() {
    let own = "sample = '1.0'\n";
    let one = || member("upgrade", &["a"], "1.2.0");
    for (case, shared_req, a, b, msg, may_move, works) in [
        ("beside another entry", "", own, own, one(), true, false),
        (
            "the workspace",
            own,
            INHERIT,
            "",
            shared("1.2.0"),
            false,
            false,
        ),
        // The new requirement excludes the patch, so Cargo leaves it.
        ("one entry", "", own, "", one(), false, true),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            b,
            ..Setup::default()
        }
        .build();
        f.patch_in_config("1.1.0");
        let before = f.files();
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(plan["quick"], false, "{case}: {plan}");
        let summary = plan["summary"].as_str().unwrap();
        let named = summary.ends_with("Cargo may also move sample in b.");
        assert_eq!(named, may_move, "{case}: {plan}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        if works {
            assert!(result["error"].is_null(), "{case}: {result}");
            assert_eq!(f.locked(), ["1.2.0"], "{case}");
        } else {
            error(&result);
            assert_eq!(f.files(), before, "{case}");
        }
    }
}

/// Cargo cannot give a patched package another version, so it is not asked to.
#[test]
fn real_cargo_is_not_asked_to_move_a_patched_package() {
    let mut f = Setup {
        a: "sample = '1.0'\n",
        ..Setup::default()
    }
    .build();
    f.patch("1.1.0");
    let result = f.change(member("upgrade", &["a"], "1.0.0"));
    assert_eq!(error(&result), "Cargo kept sample 1.1.0 for a, not 1.0.0.");
    let runs = f.host.process_runs();
    let updates: Vec<_> = runs.iter().filter(|run| run.args[0] == "update").collect();
    assert!(updates.is_empty(), "{updates:?}");
}

#[test]
fn real_cargo_reviews_a_change_of_a_patched_crate() {
    let own = "sample = '1.0'\n";
    let install = |version| member("add", &["b"], version);
    for (case, shared_req, a, b, msg, works) in [
        ("an older install", "", own, "", install("1.0.0"), false),
        ("a newer install", "", own, "", install("1.2.0"), false),
        (
            "an own entry",
            "",
            own,
            own,
            member("upgrade", &["b"], "1.2.0"),
            false,
        ),
        ("the workspace", own, INHERIT, "", shared("1.2.0"), false),
        ("the patched version", "", own, "", install("1.1.0"), true),
    ] {
        let mut f = Setup {
            shared: shared_req,
            a,
            b,
            ..Setup::default()
        }
        .build();
        f.patch("1.1.0");
        let before = f.files();
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(plan["quick"], false, "{case}: {plan}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        if works {
            assert!(result["error"].is_null(), "{case}: {result}");
            assert_eq!(f.locked(), ["1.1.0"], "{case}");
            assert!(!disk(&f.host, LOCK).contains("source = "), "{case}");
        } else {
            error(&result);
            assert_eq!(f.files(), before, "{case}");
        }
    }
}

/// Every package comes from crates.io, but the next resolve picks the patch.
#[test]
fn real_cargo_reviews_a_change_beside_an_unused_patch() {
    let own = "sample = '1.0'\n";
    for listed in [true, false] {
        for (case, shared_req, a, msg) in [
            ("own", "", own, member("upgrade", &["a"], "1.1.0")),
            ("shared", own, INHERIT, shared("1.1.0")),
        ] {
            let mut f = Setup {
                shared: shared_req,
                a,
                ..Setup::default()
            }
            .build();
            f.add_patch("1.2.0");
            if listed {
                f.cargo(&["tree"]);
            }
            let lock = disk(&f.host, LOCK);
            assert_eq!(lock.contains("[[patch.unused]]"), listed, "{case}");
            assert_eq!(f.locked(), ["1.0.0"], "{case}");
            let before = f.files();
            let plan = preview(&f.host, &mut f.panel, msg).unwrap();
            assert_eq!(plan["quick"], false, "{case} {listed}: {plan}");
            let result = apply(&f.host, &mut f.panel, &plan).unwrap();
            assert_eq!(
                error(&result),
                "Cargo kept sample 1.2.0 for a, not 1.1.0.",
                "{case} {listed}"
            );
            assert_eq!(f.files(), before, "{case} {listed}");
        }
    }
}

/// Cargo takes one source for a name in all sections of a manifest.
#[test]
fn real_cargo_never_gets_a_second_source_for_a_name() {
    const FOLDER: &str = "[dev-dependencies]\nsample = { path = '../mine' }\n";
    const REGISTRY: &str = "[dev-dependencies]\nsample = { version = '1.0', registry = 'other' }\n";
    const TARGET: &str = "[target.'cfg(unix)'.dependencies]\nsample = { path = '../mine' }\n";
    const INHERITED: &str = "[dev-dependencies]\nsample.workspace = true\n";
    const EARLY: &str = "[dev-dependencies]\nsample = { package = 'early', path = '../mine' }\n";
    let own = "sample = '1.0'\n";
    let folder = "sample = { path = 'mine' }\n";
    let install = |kind: &str, version: &str, members: &[&str]| json!({"action":"add","destination":"member","name":"sample","members":members,"kind":kind,"version":version});
    let inherit = |kind: &str| json!({"action":"add","destination":"workspace","name":"sample","members":["a"],"kind":kind,"version":"1.0.0"});
    let only = |kind: &str| install(kind, "1.0.0", &["a"]);
    for (shared, a, b, msg, whose) in [
        ("", FOLDER, "", only("normal"), "a dev-dependencies"),
        ("", FOLDER, "", only("build"), "a dev-dependencies"),
        (
            "",
            FOLDER,
            "",
            install("normal", "", &["a"]),
            "a dev-dependencies",
        ),
        // Beside a declaration, both ways to install, and one that adds it.
        (own, FOLDER, "", only("normal"), "a dev-dependencies"),
        (own, FOLDER, "", only("build"), "a dev-dependencies"),
        (own, FOLDER, "", inherit("normal"), "a dev-dependencies"),
        (own, FOLDER, "", inherit("build"), "a dev-dependencies"),
        ("", FOLDER, "", inherit("normal"), "a dev-dependencies"),
        ("", REGISTRY, "", only("normal"), "a dev-dependencies"),
        ("", REGISTRY, "", only("build"), "a dev-dependencies"),
        (own, REGISTRY, "", inherit("normal"), "a dev-dependencies"),
        (own, REGISTRY, "", inherit("build"), "a dev-dependencies"),
        ("", TARGET, "", only("build"), "a dependencies"),
        (folder, INHERITED, "", only("normal"), "a dev-dependencies"),
        ("", EARLY, "", only("normal"), "a dev-dependencies"),
        (
            "",
            "",
            FOLDER,
            install("normal", "1.0.0", &["a", "b"]),
            "b dev-dependencies",
        ),
    ] {
        let mut f = Setup {
            shared,
            a,
            b,
            fork: "1.0.0",
            fork_name: if a == EARLY { "early" } else { "sample" },
            ..Setup::default()
        }
        .build();
        let case = format!("{shared}{a}{b}{msg}");
        let before = f.files();
        let (member, section) = whose.split_once(' ').unwrap();
        assert_eq!(
            preview(&f.host, &mut f.panel, msg).unwrap_err(),
            format!(
                "{member} already has sample from another source in {section}. Cargo needs one source for a name."
            ),
            "{case}"
        );
        assert_eq!(f.files(), before, "{case}");
    }
}

#[test]
fn real_cargo_installs_beside_another_name_or_package() {
    for a in [
        "[dev-dependencies]\nsample = { package = 'early', version = '1' }\n",
        "[dev-dependencies]\nmine = { package = 'sample', path = '../mine' }\n",
    ] {
        let mut f = Setup {
            a,
            fork: "2.0.0",
            ..Setup::default()
        }
        .build();
        let result = f.change(member("add", &["a"], "1.0.0"));
        assert!(result["error"].is_null(), "{a}: {result}");
        assert_eq!(
            f.requirement("a/Cargo.toml", "dependencies", "sample"),
            "=1.0.0"
        );
        assert!(f.versions_of("a").contains(&"1.0.0".into()), "{a}");
    }
}

/// `cargo add` keeps the `package` of an entry and gives it our requirement.
#[test]
fn real_cargo_never_changes_the_entry_of_another_crate() {
    const EARLY: &str = "sample = { package = 'early', version = '1' }\n";
    const DEV: &str = "[dev-dependencies]\nsample = { package = 'early', version = '1' }\n";
    const RENAMED: &str = "sample = { package = 'early', version = '1' }\n[dev-dependencies]\nreal = { package = 'sample', version = '1.0' }\n";
    const BOTH: &str =
        "sample = { package = 'early', version = '1' }\n[dev-dependencies]\nsample = '1.1'\n";
    let own = "sample = '1.0'\n";
    let add = |members: &[&str], version: &str| member("add", members, version);
    let mut dev = add(&["a"], "1.0.0");
    dev["kind"] = json!("dev");
    for (shared, a, b, msg) in [
        ("", EARLY, own, add(&["a"], "1.1.0")),
        ("", RENAMED, own, add(&["a"], "1.0.0")),
        ("", BOTH, "", add(&["a"], "1.1.0")),
        ("", EARLY, own, add(&["a"], "")),
        ("", RENAMED, own, add(&["a"], "")),
        ("", BOTH, "", add(&["a"], "")),
        ("", EARLY, "", inherit(&["a"], "1.0.0")),
        (own, EARLY, "", inherit(&["a"], "1.0.0")),
        ("", DEV, "", dev),
        ("", EARLY, "", add(&["b", "a"], "1.0.0")),
    ] {
        let case = format!("{shared}{a}{b}{msg}");
        let mut f = Setup {
            shared,
            a,
            b,
            lock: if a == BOTH { "1.1.0" } else { "1.0.0" },
            ..Setup::default()
        }
        .build();
        let before = f.files();
        let kind = if a == DEV {
            "dev-dependencies"
        } else {
            "dependencies"
        };
        assert_eq!(
            preview(&f.host, &mut f.panel, msg).expect_err(&case),
            format!("sample already exists in [{kind}]"),
            "{case}"
        );
        assert_eq!(f.files(), before, "{case}");
        assert!(f.commands().is_empty(), "{case}");
    }
}

/// A target table is a section of its own, so the name is free outside it.
#[test]
fn real_cargo_installs_beside_another_crate_for_one_target() {
    let table =
        "[target.'cfg(unix)'.dependencies]\nsample = { package = 'early', version = '1' }\n";
    let mut f = Setup {
        a: table,
        ..Setup::default()
    }
    .build();
    let msg = member("add", &["a"], "1.0.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], true, "{plan}");
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.versions_of("a"), ["1.0.0"]);
    assert!(disk(&f.host, "a/Cargo.toml").contains(table));
}

/// The entry admits the version, so no command changes it. The check afterwards
/// moves the crate, and the patch then takes its place.
#[test]
fn real_cargo_restores_the_lockfile_that_the_final_check_moved() {
    for b in [
        "smp = { package = 'sample', version = '1' }\n",
        "[target.'cfg(all())'.dependencies]\nsample = '1'\n",
    ] {
        for (late, expected) in [
            (false, "Cargo kept sample 1.0.0 for b, not 1.1.0."),
            (true, "failed late"),
        ] {
            let mut f = Setup {
                b,
                lock: "1.2.0",
                ..Setup::default()
            }
            .build();
            f.add_patch("1.0.0");
            f.cargo(&["tree"]);
            assert_eq!(f.versions_of("b"), ["1.2.0"]);
            if late {
                f.fail_late("update", "1.1.0");
            }
            let before = f.files();
            let result = f.change(member("add", &["b"], "1.1.0"));
            assert_eq!(error(&result), expected, "{b}");
            let command = "update -p sample@1.2.0 --precise 1.1.0";
            assert_eq!(f.commands(), [command], "{b}");
            assert_eq!(f.files(), before, "{b}");
        }
    }
}

/// Nobody inherits the declaration, so no version is known for it yet.
#[test]
fn real_cargo_says_when_it_picks_the_version() {
    const DEV: &str = "[dev-dependencies]\nsample = '1.0'\n";
    let own = "sample = '1.0'\n";
    let inherits = "Inherit from workspace in b. Using existing workspace requirement =1.0.0";
    let picks = "Cargo picks the version and may move other entries of sample.";
    for (a, b, moves) in [
        (own, "", "Also moved sample to 1.0.0 in a."),
        ("", DEV, "Also moved sample to 1.0.0 in b."),
        ("", "", ""),
        // Another registry has another crate of the name.
        ("sample = { version = '1.0', registry = 'other' }\n", "", ""),
    ] {
        let mut f = Setup {
            shared: PIN,
            a,
            b,
            lock: "1.2.0",
            ..Setup::default()
        }
        .build();
        let plan = preview(&f.host, &mut f.panel, inherit(&["b"], "1.0.0")).unwrap();
        assert_eq!(plan["quick"], false, "{a}{b}");
        let summary = if moves.is_empty() {
            inherits.to_owned()
        } else {
            format!("{inherits}. {picks}")
        };
        assert_eq!(plan["summary"], summary, "{a}{b}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{a}{b}: {result}");
        assert_eq!(result["moves"], moves, "{a}{b}");
    }
}

/// What an update to 1.1.0 needs when a fork of the crate is there too.
struct Beside {
    case: &'static str,
    setup: Setup,
    msg: Value,
    quick: bool,
    /// The whole summary, when the row checks it.
    summary: &'static str,
    /// Who stays on 1.0.0, when the review says that Cargo may refuse.
    stays: &'static str,
    /// The version that moves before anything else.
    first: &'static str,
    /// The versions of `sample` afterwards. Empty when Cargo refuses.
    locked: &'static [&'static str],
}
fn beside(
    case: &'static str,
    [shared, a, b, c]: [&'static str; 4],
    fork: &'static str,
    msg: Value,
) -> Beside {
    Beside {
        case,
        setup: Setup {
            shared,
            a,
            b,
            c,
            fork,
            ..Setup::default()
        },
        msg,
        quick: false,
        summary: "",
        stays: "",
        first: "",
        locked: &[],
    }
}
impl Beside {
    fn check(self, without_graph: bool) {
        let case = format!("{}, without the graph: {without_graph}", self.case);
        let what = if self.msg["action"] == "add" {
            "install"
        } else {
            "update"
        };
        let mut f = self.setup.build();
        if without_graph {
            f.without_graph();
        }
        let before = f.files();
        let plan = preview(&f.host, &mut f.panel, self.msg).expect(&case);
        assert_eq!(plan["quick"], self.quick, "{case}: {plan}");
        let summary = plan["summary"].as_str().unwrap();
        if self.stays.is_empty() {
            assert!(!summary.contains("may refuse"), "{case}: {summary}");
        } else {
            let sentence = format!(
                "Another source also has a version of sample that fits. Cargo may refuse this {what} while {} on 1.0.0.",
                self.stays
            );
            assert!(summary.ends_with(&sentence), "{case}: {summary}");
        }
        if !self.summary.is_empty() {
            assert_eq!(summary, self.summary, "{case}");
        }
        let previewed = f.host.process_runs();
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        let commands = f.commands();
        // Cargo tries the first command for the preview, unless the change edits
        // files itself or the review says that Cargo may refuse to move the crate.
        let trial = format!("{} --dry-run", commands[0]);
        let tried = previewed.iter().any(|run| run.args.join(" ") == trial);
        let edits = !plan["files"].as_object().unwrap().is_empty();
        let refusal = !self.first.is_empty() && !self.stays.is_empty();
        assert_eq!(tried, !edits && !refusal, "{case}: {commands:?}");
        let first = format!("update -p sample@{} --precise", self.first);
        let moved_first = commands[0].starts_with("update ");
        assert_eq!(moved_first, !self.first.is_empty(), "{case}: {commands:?}");
        assert!(
            !moved_first || commands[0].starts_with(&first),
            "{commands:?}"
        );
        if self.locked.is_empty() {
            error(&result);
            assert_eq!(f.files(), before, "{case}");
            return;
        }
        assert!(result["error"].is_null(), "{case}: {result} {commands:?}");
        assert_eq!(f.locked(), self.locked, "{case}");
        call(&f.host, &mut f.panel, json!({"op":"undo"})).unwrap();
        assert_eq!(f.files(), before, "{case}");
    }
}

/// The first `cargo add` fits the fork alone, so Cargo looks no further, and
/// another member keeps the crates.io package where it is.
#[test]
fn real_cargo_moves_the_crate_first_beside_a_fork_that_fits() {
    let own = "sample = '1.0'\n";
    let upgrade = |members: &[&str]| member("upgrade", members, "1.1.0");
    for fork in ["1.1.0", "1.2.0"] {
        Beside {
            quick: true,
            first: "1.0.0",
            locked: if fork == "1.1.0" {
                &["1.1.0", "1.1.0"]
            } else {
                &["1.1.0", "1.2.0"]
            },
            ..beside("two members", ["", own, own, FORK], fork, upgrade(&["a"]))
        }
        .check(false);
    }
    // The pin of another crate has the version that `sample` leaves.
    Beside {
        quick: true,
        first: "1.0.0",
        locked: &["1.1.0", "1.1.0"],
        ..beside(
            "a pin of another crate",
            ["", own, "sample = '1.0'\nearly = '=1.0.0'\n", FORK],
            "1.1.0",
            upgrade(&["a"]),
        )
    }
    .check(false);
    Beside {
        first: "1.0.0",
        locked: &["1.1.0", "1.2.0"],
        ..beside(
            "from another line, back",
            ["", "sample = '2.0'\n", own, FORK],
            "1.2.0",
            upgrade(&["a"]),
        )
    }
    .check(false);
}

#[test]
fn real_cargo_installs_beside_a_fork_that_fits() {
    let own = "sample = '1.0'\n";
    let install = |members: &[&str]| member("add", members, "1.1.0");
    let inherit = json!({"action":"add","destination":"workspace","name":"sample","members":["b"],"kind":"normal","version":"1.1.0"});
    for (case, entries, msg) in [
        ("direct", ["", own, "", FORK], install(&["b"])),
        (
            "beside a declaration",
            [own, own, "", FORK],
            install(&["b"]),
        ),
        ("adds the declaration", ["", own, "", FORK], inherit),
        (
            "also where it is",
            ["", own, "", FORK],
            install(&["a", "b"]),
        ),
    ] {
        Beside {
            first: "1.0.0",
            locked: &["1.1.0", "1.1.0"],
            ..beside(case, entries, "1.1.0", msg)
        }
        .check(false);
    }
}

/// The pin does not admit the new version, so nothing can move first.
#[test]
fn real_cargo_may_refuse_an_install_beside_a_pin_and_a_fork() {
    for members in [&["b"][..], &["b", "a"]] {
        Beside {
            stays: "a stays",
            ..beside(
                "a pin",
                ["", PIN, "", FORK],
                "1.1.0",
                member("add", members, "1.1.0"),
            )
        }
        .check(false);
    }
}

#[test]
fn real_cargo_updates_the_workspace_beside_a_fork_that_fits() {
    let own = "sample = '1.0'\n";
    Beside {
        quick: true,
        first: "1.0.0",
        locked: &["1.1.0", "1.1.0"],
        ..beside(
            "a shared pin",
            [PIN, INHERIT, own, FORK],
            "1.1.0",
            shared("1.1.0"),
        )
    }
    .check(false);
    Beside {
        stays: "a stays",
        ..beside(
            "a pin taken along",
            [own, INHERIT, PIN, FORK],
            "1.1.0",
            shared("1.1.0"),
        )
    }
    .check(false);
}

#[test]
fn real_cargo_may_refuse_beside_a_fork_that_fits() {
    let own = "sample = '1.0'\n";
    const ALSO: &str =
        "sample = '1.0'\n[dev-dependencies]\nmine = { package = 'sample', path = '../mine' }\n";
    let upgrade = |members: &[&str]| member("upgrade", members, "1.1.0");
    Beside {
        stays: "c stays",
        ..beside(
            "another range",
            ["", PIN, own, ALSO],
            "1.1.0",
            upgrade(&["a", "b"]),
        )
    }
    .check(false);
    Beside {
        stays: "b stays",
        ..beside("a pin", ["", PIN, own, FORK], "1.1.0", upgrade(&["a"]))
    }
    .check(false);
    Beside {
        quick: true,
        locked: &["1.1.0", "1.1.0"],
        ..beside(
            "both selected",
            ["", PIN, own, FORK],
            "1.1.0",
            upgrade(&["a", "b"]),
        )
    }
    .check(false);
}

/// Nothing holds the crates.io package, or the fork does not fit.
#[test]
fn real_cargo_needs_no_first_step_beside_a_fork() {
    let own = "sample = '1.0'\n";
    const ALSO: &str =
        "sample = '1.0'\n[dev-dependencies]\nmine = { package = 'sample', path = '../mine' }\n";
    const TILDE: &str = "sample = '~1.0.0'\n";
    let upgrade = |members: &[&str]| member("upgrade", members, "1.1.0");
    for (case, entries, fork, msg) in [
        (
            "only one requirement fits it",
            ["", PIN, own, ALSO],
            "1.2.0",
            upgrade(&["a", "b"]),
        ),
        (
            "the same with a tilde",
            ["", TILDE, own, ALSO],
            "1.2.0",
            upgrade(&["a", "b"]),
        ),
        (
            "both pins selected",
            ["", PIN, PIN, FORK],
            "1.1.0",
            upgrade(&["a", "b"]),
        ),
        (
            "a pin the fork does not fit",
            ["", PIN, own, FORK],
            "1.2.0",
            upgrade(&["a"]),
        ),
        (
            "the only user",
            ["", PIN, "", FORK],
            "1.1.0",
            upgrade(&["a"]),
        ),
        (
            "the only user, no graph",
            ["", PIN, "", FORK],
            "1.1.0",
            upgrade(&["a"]),
        ),
    ] {
        Beside {
            quick: true,
            locked: if fork == "1.1.0" {
                &["1.1.0", "1.1.0"]
            } else {
                &["1.1.0", "1.2.0"]
            },
            ..beside(case, entries, fork, msg)
        }
        .check(case.ends_with("no graph"));
    }
    // The new requirement admits the version that is there.
    let mut back = beside(
        "back",
        ["", own, own, FORK],
        "1.2.0",
        member("upgrade", &["a"], "1.0.0"),
    );
    back.setup.lock = "1.1.0";
    back.locked = &["1.0.0", "1.2.0"];
    back.check(false);
}

/// The pin is rewritten, and the folder alone keeps the version it had.
#[test]
fn real_cargo_reviews_a_pin_beside_a_folder_outside() {
    let mut row = beside(
        "a pin",
        [
            "",
            "sample = '=1.0.0'\nouter = { path = '../outer' }\n",
            "",
            FORK,
        ],
        "1.1.0",
        member("upgrade", &["a"], "1.1.0"),
    );
    row.setup.outer = "1.0";
    row.stays = "a dependency of another crate stays";
    row.check(false);
}

/// Cargo.lock says who depends on the crate, also when there is no graph.
#[test]
fn real_cargo_says_that_dependencies_move_without_a_graph() {
    const OWN: &str = "sample = '1.0'\nouter = { path = '../outer' }\n";
    const INHERITS: &str = "sample.workspace = true\nouter = { path = '../outer' }\n";
    let own = "sample = '1.0'\n";
    let b_moves = "Also moves sample to 1.1.0 in b. ";
    let b_moved = "Also moved sample to 1.1.0 in b. ";
    for (a, b, outer, member_moves, member_moved, quick) in [
        (OWN, own, "1.0", b_moves, b_moved, true),
        (OWN, "", "1.0", "", "", true),
        // Two versions are left, and the folder uses the first or the second.
        (INHERITS, own, "1.0", b_moves, b_moved, false),
        (INHERITS, own, ">=1.0, <3", b_moves, b_moved, false),
    ] {
        for without_graph in [false, true] {
            let case = format!("{a}{b}{without_graph}");
            let mut f = Setup {
                shared: if a == INHERITS { RANGE } else { "" },
                a,
                b,
                // Only with a fork is there a folder outside the workspace.
                fork: "1.1.0",
                outer,
                ..Setup::default()
            }
            .build();
            if without_graph {
                f.without_graph();
            }
            let two = a == INHERITS;
            assert_eq!(f.locked().len(), 1 + usize::from(two), "{case}");
            let msg = member("upgrade", &["a"], "1.1.0");
            let plan = preview(&f.host, &mut f.panel, msg).unwrap();
            assert_eq!(plan["quick"], quick, "{case}: {plan}");
            let summary =
                format!("{member_moves}Dependencies of dependencies move to sample 1.1.0 too.");
            assert_eq!(plan["summary"], summary, "{case}");
            let result = apply(&f.host, &mut f.panel, &plan).unwrap();
            assert!(result["error"].is_null(), "{case}: {result}");
            let verb = if without_graph {
                "may have moved"
            } else {
                "moved"
            };
            let moves = format!(
                "{member_moved}Dependencies of dependencies {verb} to another version of sample too."
            );
            assert_eq!(result["moves"], moves, "{case}");
            assert_eq!(f.locked(), ["1.1.0"], "{case}");
        }
    }
}

/// Its manifest is not read, so nobody knows what it needs.
#[test]
fn real_cargo_reviews_an_update_that_a_folder_outside_may_block() {
    const A: &str = "sample = '1.0'\nouter = { path = '../outer' }\n";
    // `b` moves, so only the folder can stand in the way.
    const MOVES: &str = "Also moves sample to 1.1.0 in b. Dependencies of dependencies move to sample 1.1.0 too. Another source also has a version of sample that fits. Cargo may refuse this update while a dependency of another crate stays on 1.0.0.";
    for without_graph in [false, true] {
        for b in ["", "sample = '1.0'\n"] {
            for (outer, locked) in [("1.0", &["1.1.0", "1.1.0"][..]), ("=1.0.0", &[])] {
                let mut row = beside(
                    outer,
                    ["", A, b, FORK],
                    "1.1.0",
                    member("upgrade", &["a"], "1.1.0"),
                );
                row.setup.outer = outer;
                if !b.is_empty() {
                    row.summary = MOVES;
                }
                row.stays = "a dependency of another crate stays";
                row.first = "1.0.0";
                row.locked = locked;
                row.check(without_graph);
            }
        }
    }
}

#[test]
fn real_cargo_moves_the_crate_first_beside_a_git_fork_that_fits() {
    let own = "sample = '1.0'\n";
    let mut f = Setup {
        a: own,
        b: own,
        ..Setup::default()
    }
    .build();
    let url = repository(&f.disk.dir, &[("main", "1.1.0")]);
    f.append(
        "b/Cargo.toml",
        &format!("[dev-dependencies]\nmine = {{ package = 'sample', git = '{url}' }}\n"),
    );
    f.fetch();
    let spec = f.locked().iter().any(|v| v == "1.2.0");
    assert!(spec, "{:?}", f.locked());
    f.cargo(&["update", "-p", "sample@1.2.0", "--precise", "1.0.0"]);
    let before = f.files();
    let msg = member("upgrade", &["a"], "1.1.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], true, "{plan}");
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.locked(), ["1.1.0", "1.1.0"]);
    call(&f.host, &mut f.panel, json!({"op":"undo"})).unwrap();
    assert_eq!(f.files(), before);
}

/// The next resolve picks the patch for every entry that admits it.
#[test]
fn real_cargo_names_the_entries_that_a_patch_can_take() {
    let update = || member("upgrade", &["b"], "2.1.0");
    for (a, listed, takes) in [
        ("sample = '1.0'\n", true, "1.2.0"),
        ("sample = '1.0'\n", false, "1.2.0"),
        ("sample = '*'\n", true, "1.2.0"),
        ("sample = '=1.0.0'\n", true, ""),
        ("sample = '~1.0.0'\n", true, ""),
        ("sample = '>=1, <1.2'\n", true, ""),
    ] {
        let mut f = Setup {
            a,
            b: "sample = '2.0'\n",
            ..Setup::default()
        }
        .build();
        f.cargo(&["update", "-p", "sample@2.1.0", "--precise", "2.0.0"]);
        f.add_patch("1.2.0");
        if listed {
            f.cargo(&["tree"]);
        }
        let case = format!("{a}{listed} {:?}", f.versions_of("a"));
        let plan = preview(&f.host, &mut f.panel, update()).unwrap();
        assert_eq!(plan["quick"], false, "{case}");
        let summary = plan["summary"].as_str().unwrap();
        let named = summary == "Cargo may also move sample in a.";
        assert_eq!(named, !takes.is_empty(), "{case}: {summary}");
        assert!(named || summary.is_empty(), "{case}: {summary}");
        let before = f.versions_of("a");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{case}: {result}");
        let after = f.versions_of("a");
        if takes.is_empty() {
            assert_eq!(after, before, "{case}");
            assert_eq!(result["moves"], "", "{case}");
        } else {
            assert_eq!(after, [takes], "{case}");
            let moved = format!("Also moved sample to {takes} in a.");
            assert_eq!(result["moves"], moved, "{case}");
        }
    }
}

/// The dev entry shares the version that the others leave.
#[test]
fn real_cargo_names_an_entry_on_the_version_that_is_left() {
    let mut f = Setup {
        a: "sample = '*'\n[dev-dependencies]\nsample = '>=1'\n",
        b: "sample = '>=1, <=2'\n",
        ..Setup::default()
    }
    .build();
    f.cargo(&["update", "-p", "sample@2.1.0", "--precise", "2.0.0"]);
    assert_eq!(f.locked(), ["2.0.0"]);
    let msg = member("upgrade", &["a", "b"], "1.1.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], false, "{plan}");
    let summary = plan["summary"].as_str().unwrap();
    let named = "Cargo may also move sample in a (dev-dependencies).";
    assert!(summary.ends_with(named), "{summary}");
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(f.locked(), ["1.1.0"]);
    let moved = "Also moved sample to 1.1.0 in a (dev-dependencies).";
    assert_eq!(result["moves"], moved);
}

/// The fork is on the new line, and the crates.io package on the old one.
#[test]
fn real_cargo_leaves_an_open_range_beside_a_fork() {
    let open = "sample = '>=1'\n";
    let mut f = Setup {
        a: open,
        b: open,
        c: FORK,
        fork: "2.1.0",
        ..Setup::default()
    }
    .build();
    let newest = format!("{REG}#sample@2.1.0");
    f.cargo(&["update", "-p", &newest, "--precise", "1.0.0"]);
    let msg = member("upgrade", &["a"], "2.0.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    assert_eq!(plan["quick"], false, "{plan}");
    let summary = plan["summary"].as_str().unwrap();
    assert!(
        summary.ends_with("Cargo may also move sample in b."),
        "{summary}"
    );
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert!(f.commands()[0].starts_with("add "), "{:?}", f.commands());
    assert_eq!(f.versions_of("a"), ["2.0.0"]);
    assert_eq!(f.versions_of("b"), ["1.0.0"]);
    // The review named it, and it stayed.
    assert_eq!(result["moves"], "");
}

/// Without a graph the versions come from Cargo.lock, before and after.
#[test]
fn real_cargo_says_what_moved_without_a_graph() {
    for early in [false, true] {
        let own = "sample = '1.0'\n";
        let mut f = Setup {
            a: own,
            b: own,
            ..Setup::default()
        }
        .build();
        if early {
            f.without_graph();
        }
        let msg = member("upgrade", &["a"], "1.1.0");
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        f.without_graph();
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{early}: {result}");
        assert_eq!(result["moves"], "Also moved sample to 1.1.0 in b.");
    }
}

/// A patch supplies the entry in `[dependencies]`, so it stays. Its list can be
/// the one of the build entry, which moves.
#[test]
fn real_cargo_names_no_version_that_the_entry_excludes() {
    let may = "Cargo may have moved sample in b (dependencies).";
    for (b, graph_before, graph_after) in [
        (
            "sample = { version = '~1.1', optional = true }\n[build-dependencies]\nsample = '2'\n",
            true,
            true,
        ),
        (
            "sample = '~1.1'\n[build-dependencies]\nsample = '2'\n",
            true,
            false,
        ),
        (
            "sample = '~1.1'\n[build-dependencies]\nsample = '2'\n",
            false,
            true,
        ),
    ] {
        let case = format!("{b}{graph_before} {graph_after}");
        let mut f = Setup {
            b,
            ..Setup::default()
        }
        .build();
        f.patch("1.1.0");
        f.cargo(&["update", "-p", "sample@2.1.0", "--precise", "2.0.0"]);
        if !graph_before {
            f.without_graph();
        }
        let mut msg = member("upgrade", &["b"], "2.1.0");
        msg["kind"] = json!("build");
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        if graph_after {
            f.with_graph();
        } else {
            f.without_graph();
        }
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(result["moves"], may, "{case}");
        assert_eq!(f.versions_of("b"), ["1.1.0", "2.1.0"], "{case}");
    }
}

/// The graph gives both entries both versions, and Cargo.lock then one each.
#[test]
fn real_cargo_names_the_version_of_one_key_of_two() {
    let mut f = Setup {
        a: "sample = '1.0'\n",
        b: "one = { package = 'sample', version = '1.0' }\nzwei = { package = 'sample', version = '2.0' }\n",
        ..Setup::default()
    }
    .build();
    let msg = member("upgrade", &["a"], "1.1.0");
    let plan = preview(&f.host, &mut f.panel, msg).unwrap();
    f.without_graph();
    let result = apply(&f.host, &mut f.panel, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(
        result["moves"],
        "Also moved sample to 1.1.0 in b. Cargo may have moved sample in b."
    );
}

/// The entry of `c` was edited after Cargo.lock was written, so nobody knows its
/// version. A change that promises none says so too.
#[test]
fn real_cargo_reports_a_move_after_features_and_an_inherit() {
    let own = "sample = '1.0'\n";
    let mut features = member("add", &["a"], "");
    features["features"] = json!(["extra"]);
    for (shared, a, msg) in [
        ("", own, features),
        (own, INHERIT, inherit(&["b"], "1.0.0")),
    ] {
        let case = format!("{a}{msg}");
        let mut f = Setup {
            shared,
            a,
            c: "sample = '1'\n",
            ..Setup::default()
        }
        .build();
        let text = disk(&f.host, "c/Cargo.toml").replace("'1'", "'2'");
        f.host.add_file("c/Cargo.toml", &text);
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(
            result["moves"], "Cargo may have moved sample in c.",
            "{case}"
        );
    }
}

#[test]
fn real_cargo_reports_a_move_beside_a_fork_and_other_keys() {
    const KEYS: &str = "one = { package = 'sample', version = '1.0' }\nzwei = { package = 'sample', version = '2.0' }\n";
    let own = "sample = '1.0'\n";
    let renamed = "other = { package = 'sample', version = '1.0' }\n";
    let update = "update -p sample@1.0.0 --precise 1.1.0";
    for (case, b, c, fork, graph, first, locked) in [
        (
            "a fork",
            own,
            FORK,
            "1.2.0",
            false,
            "",
            &["1.1.0", "1.2.0"][..],
        ),
        (
            "another key beside a fork",
            renamed,
            FORK,
            "1.1.0",
            true,
            update,
            &["1.1.0", "1.1.0"],
        ),
        ("two keys", KEYS, "", "", false, "", &["1.1.0", "2.1.0"]),
    ] {
        let mut f = Setup {
            a: own,
            b,
            c,
            fork,
            ..Setup::default()
        }
        .build();
        if !graph {
            f.without_graph();
        }
        let msg = member("upgrade", &["a"], "1.1.0");
        let plan = preview(&f.host, &mut f.panel, msg).unwrap();
        assert_eq!(plan["quick"], true, "{case}: {plan}");
        let result = apply(&f.host, &mut f.panel, &plan).unwrap();
        assert!(result["error"].is_null(), "{case}: {result}");
        let commands = f.commands();
        assert!(commands[0].starts_with(first), "{case}: {commands:?}");
        assert_eq!(f.locked(), locked, "{case}");
        assert_eq!(
            result["moves"], "Also moved sample to 1.1.0 in b.",
            "{case}"
        );
    }
}

/// The page can still show an entry that is gone. Cargo would then add the crate
/// again, from the root declaration of that name or at a version it picks.
#[test]
fn real_cargo_adds_no_crate_that_a_member_lost() {
    const EARLY: &str = "sample = { package = 'early', version = '1' }\n";
    const OWN: &str = "sample = '1.0'\n";
    const DEV: &str = "[dev-dependencies]\nsample = '1.0'\n";
    const BOTH: &str = "sample = '1.0'\n[dev-dependencies]\nsample = '1.0'\n";
    for (kind, section, a, b, normal) in [
        ("normal", "dependencies", OWN, OWN, vec![]),
        (
            "dev",
            "dev-dependencies",
            BOTH,
            DEV,
            vec![("sample", None, "^1.0", None)],
        ),
    ] {
        for (shared, c) in [(EARLY, INHERIT), ("", "")] {
            for members in [&["a"][..], &["a", "b"], &["b", "a"]] {
                let case = format!("{kind} {shared}{members:?}");
                let of_kind = |mut msg: Value| {
                    msg["kind"] = json!(kind);
                    msg
                };
                let mut f = Setup {
                    shared,
                    a,
                    b,
                    c,
                    ..Setup::default()
                }
                .build();
                let removed = f.change(of_kind(member("remove", &["a"], "")));
                assert!(removed["error"].is_null(), "{case}: {removed}");
                assert!(disk(&f.host, ROOT).contains(shared), "{case}");
                assert_eq!(f.entries_of("a"), entries(&normal), "{case}");

                let (files, commands) = (f.files(), f.commands().len());
                let mut msg = of_kind(member("add", members, ""));
                msg["defaults"] = json!(false);
                assert_eq!(
                    preview(&f.host, &mut f.panel, msg).unwrap_err(),
                    format!("a no longer has sample in [{section}]. Refresh and try again."),
                    "{case}"
                );
                assert_eq!(f.files(), files, "{case}");
                assert_eq!(f.commands().len(), commands, "{case}");

                let msg = of_kind(member("add", &["a"], "1.0.0"));
                let plan = preview(&f.host, &mut f.panel, msg).unwrap();
                assert_eq!(plan["quick"], true, "{case}: {plan}");
                let result = apply(&f.host, &mut f.panel, &plan).unwrap();
                assert!(result["error"].is_null(), "{case}: {result}");
                let installed = ("sample", None, "=1.0.0", (kind == "dev").then_some(kind));
                let expected = [normal.as_slice(), &[installed]].concat();
                assert_eq!(f.entries_of("a"), entries(&expected), "{case}");
            }
        }
    }
}

/// Only the requirement it was asked to write says that a failed add did its work.
#[test]
fn real_cargo_a_failed_add_counts_unless_it_wrote_its_requirement() {
    for (case, a, lock, by_hand) in [
        ("an edit by hand", "sample = '1.0'\n", "1.0.0", true),
        ("there already", "sample = '1.1.0'\n", "1.1.0", false),
    ] {
        let mut f = Setup {
            a,
            b: "sample = '1.0'\n",
            lock,
            ..Setup::default()
        }
        .build();
        let before = f.files();
        f.fail_add_for("a");
        f.after(move |host, args| {
            if by_hand && args[0] == "add" && changes_files(args) {
                let text = disk(host, "a/Cargo.toml");
                host.add_file("a/Cargo.toml", &format!("{text}# by hand\n"));
            }
        });
        let result = f.change(member("upgrade", &["a", "b"], "1.1.0"));
        let reason = result["error"].as_str().unwrap_or_default();
        assert!(reason.contains("the second add failed"), "{case}: {result}");
        assert_eq!(
            result["undo"], "Undo is not offered: the change failed.",
            "{case}"
        );
        assert_eq!(f.files(), before, "{case}");
    }
}

#[test]
fn real_cargo_an_unreadable_file_at_the_end_restores_the_others() {
    let mut f = Setup {
        a: "sample = '1.0'\n",
        b: "sample = '1.0'\n",
        ..Setup::default()
    }
    .build();
    let saved = |f: &Fixture| ["a/Cargo.toml", LOCK].map(|path| disk(&f.host, path));
    let before = saved(&f);
    f.after(|host, args| {
        if args[0] == "add" && changes_files(args) {
            host.add_file_bytes("b/Cargo.toml", b"\xff");
        }
    });
    let result = f.change(member("upgrade", &["a"], "2.1.0"));
    let reason = error(&result);
    assert!(reason.starts_with("Cannot read b/Cargo.toml."), "{result}");
    assert_eq!(saved(&f), before, "{result}");
    assert_eq!(
        result["diff"],
        format!("Cannot show what changed. {reason}")
    );
    assert_eq!(result["undo"], "Undo is not offered: the change failed.");
}

/// The change never writes `b`, so an edit there is no part of it. A later one
/// does not stand in the way of Undo either.
#[test]
fn real_cargo_undo_leaves_an_edit_of_another_manifest() {
    for later in ["", "# later\n"] {
        let mut f = Setup {
            a: "sample = '1.0'\n",
            b: "sample = '1.0'\n",
            ..Setup::default()
        }
        .build();
        let mut expected = f.files();
        expected[2].push_str(&format!("# by hand\n{later}"));
        f.after(|host, args| {
            if args[0] == "add" && changes_files(args) {
                let text = disk(host, "b/Cargo.toml");
                host.add_file("b/Cargo.toml", &format!("{text}# by hand\n"));
            }
        });
        let result = f.change(member("upgrade", &["a"], "2.0.0"));
        assert!(result["error"].is_null(), "{result}");
        assert_eq!(result["undo"], "");
        f.append("b/Cargo.toml", later);
        call(&f.host, &mut f.panel, json!({"op":"undo"})).unwrap();
        assert_eq!(f.files(), expected, "{later}");
    }
}

/// Cargo gives both members their new requirement, and then an editor saves an
/// older text over one of them.
#[test]
fn real_cargo_a_save_over_the_new_requirement_fails() {
    for path in ["a/Cargo.toml", "b/Cargo.toml"] {
        let mut f = Setup {
            a: "sample = '1.0'\n",
            b: "sample = '1.0'\n",
            ..Setup::default()
        }
        .build();
        let before = f.files();
        let old = disk(&f.host, path);
        f.after(move |host, args| {
            let last = args[0] == "add" && args.last().unwrap() == "b";
            if last && changes_files(args) {
                host.add_file(path, &format!("{old}# by hand\n"));
            }
        });
        let result = f.change(member("upgrade", &["a", "b"], "1.1.0"));
        let error = format!("{path} changed during apply");
        assert_eq!(result["error"], error, "{result}");
        assert_eq!(result["undo"], "Undo is not offered: the change failed.");
        assert_eq!(f.files(), before, "{path}");
    }
}

/// The forms of an entry that Cargo writes are no save over it.
#[test]
fn real_cargo_a_requirement_counts_in_every_form() {
    let configure = |version: &str, kind: &str| {
        let mut msg = member("add", &["a"], version);
        msg["features"] = json!(["extra"]);
        msg["kind"] = json!(kind);
        msg
    };
    let upgrade = |kind: &str| {
        let mut msg = member("upgrade", &["a"], "1.1.0");
        msg["kind"] = json!(kind);
        msg
    };
    for (a, lock, msg, section, expected) in [
        // Only features.
        (
            "sample = '~1.0'\n",
            "1.0.0",
            configure("", "normal"),
            "dependencies",
            "~1.0",
        ),
        // Features beside a requirement that is there already.
        (
            "sample = '=1.1.0'\n",
            "1.1.0",
            configure("1.1.0", "normal"),
            "dependencies",
            "=1.1.0",
        ),
        (
            "sample = '=1.0.0'\n",
            "1.0.0",
            upgrade("normal"),
            "dependencies",
            "=1.1.0",
        ),
        (
            "sample = { version = '~1.0', features = ['extra'] }\n",
            "1.0.0",
            upgrade("normal"),
            "dependencies",
            "~1.1.0",
        ),
        (
            "sample.version = '1.0'\n",
            "1.0.0",
            upgrade("normal"),
            "dependencies",
            "1.1.0",
        ),
        (
            "[dependencies.sample]\nversion = '1.0'\n",
            "1.0.0",
            upgrade("normal"),
            "dependencies",
            "1.1.0",
        ),
        (
            "[dev-dependencies]\nsample = '~1.0'\n",
            "1.0.0",
            upgrade("dev"),
            "dev-dependencies",
            "~1.1.0",
        ),
        (
            "[build-dependencies]\nsample = '1.0'\n",
            "1.0.0",
            upgrade("build"),
            "build-dependencies",
            "1.1.0",
        ),
    ] {
        let mut f = Setup {
            a,
            lock,
            ..Setup::default()
        }
        .build();
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{a}: {result}");
        assert_eq!(result["unchanged"], false, "{a}");
        let requirement = f.requirement("a/Cargo.toml", section, "sample");
        assert_eq!(requirement, expected, "{a}");
    }
}

/// Cargo refuses the old names of the sections, so no change writes to them.
#[test]
fn real_cargo_refuses_an_old_section_name_in_the_preview() {
    let mut f = Setup {
        a: "[dev-dependencies]\nsample = '1.0'\n",
        ..Setup::default()
    }
    .build();
    let text = disk(&f.host, "a/Cargo.toml")
        .replace("2024", "2021")
        .replace("dev-", "dev_");
    f.host.add_file("a/Cargo.toml", &text);
    let mut msg = member("upgrade", &["a"], "1.1.0");
    msg["kind"] = json!("dev");
    let refused = preview(&f.host, &mut f.panel, msg).unwrap_err();
    assert!(refused.contains("dev_dependencies"), "{refused}");
}

/// A choice of features for these members' entries, without a version.
fn configure(members: &[&str], features: &[&str], defaults: Option<bool>) -> Value {
    let mut msg = member("add", members, "");
    msg["features"] = json!(features);
    if let Some(on) = defaults {
        msg["defaults"] = json!(on);
    }
    msg
}
fn change_members(changes: Value) -> Value {
    json!({"action":"membership","key":"sample","name":"sample","changes":changes})
}
fn remove_shared() -> Value {
    json!({"action":"remove","destination":"root","name":"sample","members":[],"kind":"normal"})
}

/// An editor saves the text from before the change over a manifest while Cargo
/// runs. Cargo ends well each time, so only the files tell.
#[test]
fn real_cargo_a_save_over_any_part_of_a_change_fails() {
    const ONE: &str = "sample = '1.0'\n";
    const INHERITS: &str = "sample.workspace = true\n";
    let update = |version| shared(version);
    let remove = || member("remove", &["a"], "");
    for (case, root, a, b, msg, path, command) in [
        (
            "shared requirement",
            PIN,
            INHERITS,
            "",
            update("1.1.0"),
            ROOT,
            "tree",
        ),
        (
            "while the lockfile moves",
            ONE,
            INHERITS,
            "",
            update("2.0.0"),
            ROOT,
            "update",
        ),
        (
            "a pin that is updated too",
            "",
            PIN,
            PIN,
            member("upgrade", &["a"], "1.1.0"),
            "b/Cargo.toml",
            "add",
        ),
        ("removal", "", ONE, ONE, remove(), "a/Cargo.toml", "remove"),
        (
            "inherited removal",
            ONE,
            INHERITS,
            "",
            remove(),
            "a/Cargo.toml",
            "remove",
        ),
        (
            "inherited features",
            ONE,
            INHERITS,
            "",
            configure(&["a"], &["extra"], None),
            "a/Cargo.toml",
            "tree",
        ),
        (
            "own features",
            "",
            ONE,
            "",
            configure(&["a"], &["extra"], None),
            "a/Cargo.toml",
            "add",
        ),
        (
            "no default features",
            "",
            ONE,
            "",
            configure(&["a"], &[], Some(false)),
            "a/Cargo.toml",
            "add",
        ),
        (
            "a new member",
            ONE,
            INHERITS,
            "",
            change_members(json!({"b":true})),
            "b/Cargo.toml",
            "tree",
        ),
        (
            "a member less",
            ONE,
            INHERITS,
            INHERITS,
            change_members(json!({"b":false})),
            "b/Cargo.toml",
            "tree",
        ),
        (
            "a new declaration",
            "",
            "",
            "",
            inherit(&["a"], "1.0.0"),
            ROOT,
            "tree",
        ),
        (
            "its first member",
            "",
            "",
            "",
            inherit(&["a"], "1.0.0"),
            "a/Cargo.toml",
            "tree",
        ),
        (
            "shared removal",
            ONE,
            INHERITS,
            ONE,
            remove_shared(),
            ROOT,
            "tree",
        ),
        (
            "its inherited use",
            ONE,
            INHERITS,
            ONE,
            remove_shared(),
            "a/Cargo.toml",
            "tree",
        ),
    ] {
        let mut f = Setup {
            shared: root,
            a,
            b,
            ..Setup::default()
        }
        .build();
        let mut expected = f.files();
        let saved = format!("{}# by hand\n", disk(&f.host, path));
        // Only the plugin writes the file in these, so the restore leaves the edit.
        if matches!(command, "tree" | "update") {
            let place = f.disk.paths.iter().position(|p| *p == path).unwrap();
            expected[place] = saved.clone();
        }
        let ran = Rc::new(std::cell::Cell::new(false));
        let hook = ran.clone();
        f.after(move |host, args| {
            if args[0] == command && changes_files(args) {
                hook.set(true);
                host.add_file(path, &saved);
            }
        });
        let result = f.change(msg);
        assert!(ran.get(), "{case}: {result}");
        let error = result["error"].as_str().unwrap_or_default();
        let changed = format!("{path} changed during apply");
        assert!(error.starts_with(&changed), "{case}: {result}");
        assert_eq!(
            result["undo"], "Undo is not offered: the change failed.",
            "{case}"
        );
        assert_eq!(f.files(), expected, "{case}");
    }
}

/// Somebody edits another part of a manifest while Cargo runs. The change is there
/// at the end, in whatever form its entry has, so it is a success.
#[test]
fn real_cargo_a_change_passes_beside_an_edit_of_its_manifest() {
    const ONE: &str = "sample = '1.0'\n";
    const INHERITS: &str = "sample.workspace = true\n";
    const BOTH: &str = "sample = '1.0'\n[dev-dependencies]\nsample = '1.0'\n";
    const OPTIONAL: &str =
        "sample = { version = '1.0', optional = true }\n[features]\nx = ['dep:sample']\n";
    let with = |mut msg: Value, fields: Value| {
        for (key, value) in fields.as_object().unwrap() {
            msg[key] = value.clone();
        }
        msg
    };
    let upgrade = || member("upgrade", &["a"], "1.1.0");
    let install = || member("add", &["a"], "1.1.0");
    let remove = || member("remove", &["a"], "");
    let dev = json!({"kind":"dev"});
    let cases = [
        ("shared line", ONE, INHERITS, "", shared("2.0.0")),
        (
            "shared table",
            "sample = { version = '1.0', features = ['extra'] }\n",
            INHERITS,
            "",
            shared("2.1.0"),
        ),
        (
            "shared dotted",
            "sample.version = '1.0'\n",
            INHERITS,
            "",
            shared("2.1.0"),
        ),
        ("shared, lockfile only", ONE, INHERITS, "", shared("1.1.0")),
        ("shared with a pin", PIN, INHERITS, PIN, shared("1.1.0")),
        ("two uses, dev", "", BOTH, "", with(upgrade(), dev.clone())),
        ("two uses, removal", "", BOTH, "", remove()),
        ("optional", "", OPTIONAL, "", upgrade()),
        ("optional removal", "", OPTIONAL, "", remove()),
        (
            "optional table",
            "",
            "early = '1.0'\n[dependencies.sample]\nversion = '1.0'\noptional = true\n",
            "",
            upgrade(),
        ),
        ("removal drops the declaration", ONE, INHERITS, "", remove()),
        (
            "removal keeps the declaration",
            ONE,
            INHERITS,
            INHERITS,
            remove(),
        ),
        (
            "removal of a renamed entry",
            "",
            "mine = { package = 'sample', version = '1.0' }\n",
            "",
            remove(),
        ),
        (
            "removal from two",
            "",
            ONE,
            ONE,
            member("remove", &["a", "b"], ""),
        ),
        (
            "target uses",
            ONE,
            "sample.workspace = true\n[target.'cfg(unix)'.dependencies]\nsample.workspace = true\n",
            "",
            remove_shared(),
        ),
        (
            "install",
            "",
            "",
            "",
            with(
                member("add", &["a", "b"], "1.1.0"),
                json!({"features":["extra", "std"],"defaults":false}),
            ),
        ),
        (
            "install, default named",
            "",
            "",
            "",
            with(install(), json!({"features":["default"]})),
        ),
        ("there already", "", "sample = '=1.1.0'\n", "", install()),
        ("install dev", "", "", "", with(install(), dev)),
        (
            "inherit",
            "",
            "",
            "",
            with(inherit(&["a"], "1.0.0"), json!({"features":["extra"]})),
        ),
        (
            "defaults on",
            "",
            "sample = { version = '1.0', default-features = false }\n",
            "",
            configure(&["a"], &["extra"], Some(true)),
        ),
        (
            "inherited features",
            "sample = { version = '1.0', default-features = false }\n",
            "sample = { workspace = true, features = ['std'] }\n",
            "",
            configure(&["a"], &["extra"], Some(true)),
        ),
        (
            "own and inherited",
            ONE,
            INHERITS,
            ONE,
            configure(&["a", "b"], &["extra"], None),
        ),
        (
            "membership",
            ONE,
            INHERITS,
            "",
            change_members(json!({"a":false,"b":true})),
        ),
        (
            "update all",
            ONE,
            INHERITS,
            ONE,
            json!({"action":"updateAll","scope":"","specs":["sample@1.0.0"]}),
        ),
    ];
    for (case, root, a, b, msg) in cases {
        let mut f = Setup {
            shared: root,
            a,
            b,
            ..Setup::default()
        }
        .build();
        let edited = Rc::new(std::cell::Cell::new(false));
        let hook = edited.clone();
        f.after(move |host, args| {
            if args[0] != "metadata" && changes_files(args) && !hook.replace(true) {
                let text = disk(host, "a/Cargo.toml");
                let text = text.replace("edition", "description = 'by hand'\nedition");
                host.add_file("a/Cargo.toml", &text);
            }
        });
        let result = f.change(msg);
        assert!(edited.get(), "{case}: {result}");
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(result["unchanged"], false, "{case}");
        let text = disk(&f.host, "a/Cargo.toml");
        assert!(text.contains("description = 'by hand'"), "{case}: {text}");
    }
}

/// Adds a comment to a file by hand.
fn edit_by_hand(host: &MockHost, path: &str) {
    let text = disk(host, path);
    host.add_file(path, &format!("# by hand\n{text}"));
}
/// A hook that edits this file once, after the first command that changes files.
fn edit_during(path: &'static str) -> impl Fn(&MockHost, &[String]) {
    let edited = std::cell::Cell::new(false);
    move |host, args| {
        if args[0] != "metadata" && changes_files(args) && !edited.replace(true) {
            edit_by_hand(host, path);
        }
    }
}
fn undo(f: &mut Fixture) {
    call(&f.host, &mut f.panel, json!({"op":"undo"})).unwrap();
}

/// What `cargo remove` does to the root.
#[derive(Clone, Copy, PartialEq)]
enum Root {
    Stays,
    /// It loses an entry or a header.
    Loses,
    /// Only its line ends change.
    Layout,
}

/// Cargo writes the root again on every removal, also when it takes nothing out.
#[test]
fn real_cargo_undo_takes_back_only_what_a_removal_altered() {
    const ONE: &str = "sample = '1.0'\n";
    const INHERITS: &str = "sample.workspace = true\n";
    type Form = fn(&str) -> String;
    let same: Form = |text| text.to_owned();
    let crlf: Form = |text| text.replace('\n', "\r\n");
    let open: Form = |text| text.trim_end().to_owned();
    let cases = [
        (
            "still inherited",
            ONE,
            same,
            INHERITS,
            INHERITS,
            Root::Stays,
        ),
        (
            "own entries",
            "early = '1.0'\n",
            same,
            ONE,
            "early.workspace = true\n",
            Root::Stays,
        ),
        (
            "a profile in use",
            "sample = '1.0'\n[profile.dev.package.sample]\nopt-level = 1\n",
            same,
            INHERITS,
            INHERITS,
            Root::Stays,
        ),
        ("the last use", ONE, same, INHERITS, "", Root::Loses),
        ("an empty table", "", same, ONE, ONE, Root::Loses),
        (
            "another unused one",
            "sample = '1.0'\nearly = '1.0'\n",
            same,
            INHERITS,
            INHERITS,
            Root::Loses,
        ),
        (
            "a header",
            "sample = '1.0'\n[profile]\n[profile.dev]\nopt-level = 1\n",
            same,
            INHERITS,
            INHERITS,
            Root::Loses,
        ),
        ("line endings", ONE, crlf, INHERITS, INHERITS, Root::Layout),
        (
            "line endings and a string",
            "sample = '1.0'\n[workspace.metadata]\ntext = \"\"\"\none\ntwo\"\"\"\n",
            crlf,
            INHERITS,
            INHERITS,
            Root::Layout,
        ),
        (
            "no last line end",
            ONE,
            open,
            INHERITS,
            INHERITS,
            Root::Layout,
        ),
    ];
    for (case, shared, form, a, b, root) in cases {
        for run in ["no edit", "an edit", "a save over it"] {
            let mut f = Setup {
                shared,
                a,
                b,
                ..Setup::default()
            }
            .build();
            let old = form(&disk(&f.host, ROOT));
            f.host.add_file(ROOT, &old);
            let before = f.files();
            f.after(move |host, args| {
                if args[0] == "remove" && changes_files(args) {
                    match run {
                        "an edit" => edit_by_hand(host, ROOT),
                        "a save over it" => host.add_file(ROOT, &format!("# by hand\n{old}")),
                        _ => {}
                    }
                }
            });
            let result = f.change(member("remove", &["a"], ""));
            assert!(result["error"].is_null(), "{case}, {run}: {result}");
            assert_eq!(result["unchanged"], false, "{case}, {run}");
            assert_eq!(result["undo"], "", "{case}, {run}");
            let altered = match root {
                Root::Stays => false,
                Root::Loses => run != "a save over it",
                Root::Layout => run == "no edit",
            };
            let diff = result["diff"].as_str().unwrap();
            let shown = diff.contains("--- Cargo.toml");
            assert_eq!(shown, altered, "{case}, {run}: {diff}");
            let mut expected = before;
            if !altered {
                expected[0] = disk(&f.host, ROOT);
                assert_eq!(expected[0].contains("# by hand"), run != "no edit");
            }
            undo(&mut f);
            assert_eq!(f.files(), expected, "{case}, {run}");
        }
    }
}

/// A change that alters nothing leaves the Undo of the one before it, also when
/// somebody edits a manifest meanwhile.
#[test]
fn real_cargo_nothing_to_change_keeps_the_undo_before() {
    let pin = "sample = \"=1.1.0\"\n";
    for (case, b, edited, altered) in [
        ("elsewhere", pin, "a/Cargo.toml", false),
        ("the root", pin, ROOT, false),
        ("the same manifest", pin, "b/Cargo.toml", false),
        ("no edit", pin, "", false),
        ("quotes", "sample = '=1.1.0'\n", "", true),
        (
            "a feature list",
            "[dependencies.sample]\nversion = \"=1.1.0\"\noptional = true\n",
            "",
            true,
        ),
    ] {
        let mut f = Setup {
            b,
            c: "early = '1.0'\n",
            lock: "1.1.0",
            ..Setup::default()
        }
        .build();
        let first = f.files();
        let mut msg = member("upgrade", &["c"], "1.1.0");
        msg["name"] = json!("early");
        let result = f.change(msg);
        assert!(result["error"].is_null(), "{case}: {result}");
        let second = f.files();
        assert_ne!(second, first, "{case}");
        if !edited.is_empty() {
            f.after(edit_during(edited));
        }
        let result = f.change(member("add", &["b"], "1.1.0"));
        assert!(result["error"].is_null(), "{case}: {result}");
        assert_eq!(result["unchanged"], !altered, "{case}: {result}");
        assert_eq!(result["undo"], "", "{case}");
        assert_eq!(result["moves"], "", "{case}");
        let diff = result["diff"].as_str().unwrap();
        assert!(!diff.contains("by hand"), "{case}: {diff}");
        let mut expected = if altered { second } else { first };
        if let Some(place) = f.disk.paths.iter().position(|path| *path == edited) {
            expected[place].insert_str(0, "# by hand\n");
        }
        undo(&mut f);
        assert_eq!(f.files(), expected, "{case}");
    }
}

/// An edit goes with the Undo only in a file that the change altered too.
#[test]
fn real_cargo_undo_keeps_an_edit_beside_each_change() {
    const ONE: &str = "sample = '1.0'\n";
    const INHERITS: &str = "sample.workspace = true\n";
    const OPTIONAL: &str =
        "sample = { version = '1.0', optional = true }\n[features]\nx = ['dep:sample']\n";
    const A: &str = "a/Cargo.toml";
    const B: &str = "b/Cargo.toml";
    let all = json!({"action":"updateAll","scope":"","specs":["sample@1.0.0"]});
    let moves = change_members(json!({"a":false,"b":true}));
    let remove = member("remove", &["a"], "");
    let upgrade = member("upgrade", &["a"], "1.1.0");
    let update = shared("1.1.0");
    for (case, root, a, msg, edited, altered) in [
        ("removal", "", OPTIONAL, &remove, B, false),
        ("removal", "", OPTIONAL, &remove, A, true),
        ("upgrade", "", ONE, &upgrade, ROOT, false),
        ("upgrade", "", ONE, &upgrade, A, true),
        ("shared pin", PIN, INHERITS, &update, A, false),
        ("shared pin", PIN, INHERITS, &update, ROOT, true),
        ("lockfile only", ONE, INHERITS, &update, ROOT, false),
        ("update all", ONE, INHERITS, &all, B, false),
        ("membership", ONE, INHERITS, &moves, ROOT, false),
        ("membership", ONE, INHERITS, &moves, B, true),
    ] {
        let mut f = Setup {
            shared: root,
            a,
            ..Setup::default()
        }
        .build();
        let mut expected = f.files();
        f.after(edit_during(edited));
        let result = f.change(msg.clone());
        assert!(result["error"].is_null(), "{case}, {edited}: {result}");
        assert_eq!(result["undo"], "", "{case}, {edited}");
        let text = disk(&f.host, edited);
        assert!(text.contains("# by hand"), "{case}, {edited}: {text}");
        let diff = result["diff"].as_str().unwrap();
        let shown = diff.contains(&format!("--- {edited}"));
        assert_eq!(shown, altered, "{case}, {edited}: {diff}");
        if !altered {
            let place = f.disk.paths.iter().position(|path| *path == edited);
            expected[place.unwrap()].insert_str(0, "# by hand\n");
        }
        undo(&mut f);
        assert_eq!(f.files(), expected, "{case}, {edited}");
    }
}

/// A failed removal puts a root that is no member back only when Cargo altered it.
#[test]
fn real_cargo_a_failed_removal_leaves_an_edit_of_the_root() {
    const INHERITS: &str = "sample.workspace = true\n";
    for (case, b, crlf, edit, stays) in [
        ("still inherited", INHERITS, false, "# by hand\n", true),
        ("the last use", "", false, "# by hand\n", false),
        ("line endings", INHERITS, true, "", false),
        ("not readable", INHERITS, false, "[by hand\n", true),
    ] {
        let mut f = Setup {
            shared: "sample = '1.0'\n",
            a: INHERITS,
            b,
            ..Setup::default()
        }
        .build();
        if crlf {
            let text = disk(&f.host, ROOT).replace('\n', "\r\n");
            f.host.add_file(ROOT, &text);
        }
        let mut expected = f.files();
        f.fail_late("remove", "a");
        f.after(move |host, args| {
            if args[0] == "remove" && changes_files(args) {
                let text = disk(host, ROOT);
                assert!(!text.contains('\r'), "{case}: Cargo wrote the root");
                host.add_file(ROOT, &format!("{edit}{text}"));
            }
        });
        let result = f.change(member("remove", &["a"], ""));
        let mut reason = "failed late".to_owned();
        if stays {
            expected[0].insert_str(0, edit);
            reason.push_str("\nCould not restore Cargo.toml. It changed during apply.");
        }
        assert_eq!(error(&result), reason, "{case}");
        assert_eq!(f.files(), expected, "{case}");
        assert_eq!(result["unchanged"], !stays, "{case}");
    }
}

/// A root that is a member goes back whole once its own command has started, and
/// before that only when Cargo altered it.
#[test]
fn real_cargo_a_failed_removal_from_a_root_that_is_a_member() {
    const ONE: &str = "sample = '1.0'\n";
    const INHERITS: &str = "sample.workspace = true\n";
    const PACKAGE: &str = "[package]\nname = 'root'\nversion = '0.1.0'\nedition = '2024'\n[lib]\npath = 'a/src/lib.rs'\n[dependencies]\n";
    let comment = |now: &str, _: &str| format!("# by hand\n{now}");
    let entry = |now: &str, _: &str| {
        let new = "sample = { workspace = true, features = ['extra'] }\n";
        now.replace(INHERITS, new)
    };
    let old_text = |_: &str, old: &str| format!("# by hand\n{old}");
    let both = "sample = '1.0'\nearly = '1.0'\n";
    let mut wrong = vec![];
    for (case, declared, members, fails, path, edit, stays) in [
        (
            "not started",
            ONE,
            &["a", "root"][..],
            "a",
            ROOT,
            comment as fn(&str, &str) -> String,
            true,
        ),
        (
            "not started, its entry",
            ONE,
            &["a", "root"],
            "a",
            ROOT,
            entry,
            true,
        ),
        (
            "not started, altered",
            both,
            &["a", "root"],
            "a",
            ROOT,
            comment,
            false,
        ),
        (
            "another member",
            ONE,
            &["a", "b"],
            "a",
            "b/Cargo.toml",
            comment,
            true,
        ),
        (
            "fails itself",
            ONE,
            &["a", "root"],
            "root",
            ROOT,
            comment,
            false,
        ),
        ("fails alone", ONE, &["root"], "root", ROOT, comment, false),
        (
            "old text saved",
            ONE,
            &["root"],
            "root",
            ROOT,
            old_text,
            false,
        ),
        (
            "done before",
            ONE,
            &["root", "a"],
            "a",
            ROOT,
            comment,
            false,
        ),
    ] {
        let mut f = Setup {
            shared: format!("{declared}{PACKAGE}{INHERITS}").leak(),
            a: INHERITS,
            b: INHERITS,
            ..Setup::default()
        }
        .build();
        let mut expected = f.files();
        let place = f.disk.paths.iter().position(|p| *p == path).unwrap();
        let old = expected[place].clone();
        let saved = Rc::new(RefCell::new(String::new()));
        let edited = saved.clone();
        f.fail_late("remove", fails);
        f.after(move |host, args| {
            let ran = args[0] == "remove" && args.last().is_some_and(|a| a == fails);
            if ran && changes_files(args) {
                let now = disk(host, path);
                let text = edit(&now, &old);
                assert_ne!(text, now, "{case}");
                host.add_file(path, &text);
                *edited.borrow_mut() = text;
            }
        });
        let result = f.change(member("remove", members, ""));
        assert!(!saved.borrow().is_empty(), "{case}: nobody edited");
        let mut reason = "failed late".to_owned();
        if stays {
            expected[place].clone_from(&saved.borrow());
            reason.push_str(&format!(
                "\nCould not restore {path}. It changed during apply."
            ));
        }
        if error(&result) != reason || f.files() != expected || result["unchanged"] == stays {
            wrong.push(format!("{case}: {result}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
