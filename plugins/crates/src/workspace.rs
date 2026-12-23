use super::*;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use toml_edit::{DocumentMut, Item};

pub const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
pub const ROOT: &str = "Cargo.toml";
pub const LOCK: &str = "Cargo.lock";

#[derive(Deserialize)]
struct Metadata {
    workspace_root: String,
    workspace_members: Vec<String>,
    packages: Vec<Package>,
    resolve: Option<Graph>,
}
#[derive(Deserialize)]
struct Graph {
    nodes: Vec<Node>,
}
#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Edge>,
}
#[derive(Deserialize)]
struct Edge {
    pkg: String,
    dep_kinds: Vec<Kind>,
}
#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
    target: Option<String>,
}
#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    manifest_path: String,
    #[serde(default)]
    authors: Vec<String>,
    source: Option<String>,
    dependencies: Vec<Spec>,
}
#[derive(Deserialize)]
struct Spec {
    name: String,
    rename: Option<String>,
    req: String,
    source: Option<String>,
    kind: Option<String>,
    target: Option<String>,
    features: Vec<String>,
    uses_default_features: bool,
    optional: bool,
}
#[derive(Serialize)]
pub struct Dependency {
    pub name: String,
    pub key: String,
    pub member: String,
    pub kind: String,
    pub version: String,
    pub req: String,
    pub shared: bool,
    pub registry: bool,
    /// Where the entry says the crate comes from. A folder has no source.
    #[serde(skip)]
    pub source: Option<String>,
    pub target: Option<String>,
    git: bool,
    optional: bool,
    pub features: Vec<String>,
    pub defaults: bool,
}
#[derive(Serialize)]
pub struct Declaration {
    pub key: String,
    pub name: String,
    pub version: String,
    pub registry: bool,
    pub defaults: bool,
    pub inheritors: BTreeSet<String>,
    pub protected: BTreeMap<String, &'static str>,
    git: bool,
    shared: bool,
    features: Vec<String>,
    pub req: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub members: BTreeMap<String, String>,
    pub deps: Vec<Dependency>,
    pub workspace_deps: Vec<Declaration>,
    pub has_workspace: bool,
    workspace_versions: BTreeMap<String, Option<String>>,
    transitive: Vec<Value>,
    authors: BTreeMap<String, Vec<String>>,
    resolved: bool,
    #[serde(skip)]
    pub files: BTreeMap<String, String>,
    #[serde(skip)]
    lock: OnceCell<DocumentMut>,
    #[serde(skip)]
    pub root: String,
    /// The package version of each member, as Cargo.lock names it.
    #[serde(skip)]
    pub member_versions: BTreeMap<String, String>,
}

pub fn section(kind: &str) -> Outcome<&'static str> {
    match kind {
        "normal" => Ok("dependencies"),
        "dev" => Ok("dev-dependencies"),
        "build" => Ok("build-dependencies"),
        _ => Err("Invalid dependency kind".into()),
    }
}
pub fn parse(text: &str) -> Outcome<DocumentMut> {
    text.parse::<DocumentMut>().map_err(|e| e.to_string())
}
pub fn normalize(s: &str) -> String {
    let p = s.replace('\\', "/");
    let p = p.strip_prefix("//?/").unwrap_or(&p).trim_end_matches('/');
    if let Some(rest) = p.strip_prefix("UNC/") {
        return format!("//{rest}");
    }
    let mut path = p.to_owned();
    if path.as_bytes().get(1) == Some(&b':') {
        path[..1].make_ascii_uppercase();
    }
    path
}
pub fn relative(root: &str, manifest: &str) -> Outcome<String> {
    let path = normalize(manifest);
    let rel = path
        .strip_prefix(root)
        .and_then(|s| s.strip_prefix('/'))
        .ok_or("Member outside project")?;
    if rel.split('/').next_back() != Some(ROOT)
        || rel.split('/').any(|s| {
            matches!(s, "" | "." | "..") || s.contains(':') || s.chars().any(char::is_control)
        })
    {
        return Err("Invalid workspace manifest path".into());
    }
    Ok(rel.into())
}
/// The text of a project file on disk, without a byte order mark. `read_file`
/// returns the editor's text instead, which can be older than what Cargo wrote.
pub fn disk_text(project: &host::Project, path: &str) -> Outcome<String> {
    let bytes = project.read_bytes(path).map_err(explain)?;
    let text = String::from_utf8(bytes).map_err(|e| format!("Cannot read {path}. {e}"))?;
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.into(),
        None => text,
    })
}
fn git(source: &Option<String>) -> bool {
    source.as_deref().is_some_and(|s| s.starts_with("git+"))
}
/// A package that Cargo.lock lists.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Locked {
    pub version: String,
    /// As an entry of a member names it, without the commit. A folder has none.
    pub source: Option<String>,
}
impl Locked {
    /// It comes from crates.io, not from a folder, Git or another registry.
    pub fn registry(&self) -> bool {
        self.source.as_deref() == Some(REGISTRY)
    }
}
pub type LockedVersions = BTreeMap<(String, String, String), BTreeSet<Locked>>;
/// The packages that Cargo.lock lists, by name.
type Listed = BTreeMap<String, Vec<Locked>>;

fn field(package: &toml_edit::Table, key: &str, missing: &str) -> Outcome<String> {
    let value = package.get(key).and_then(Item::as_str).map(str::to_owned);
    value.ok_or(missing.to_owned())
}
fn listed(packages: &toml_edit::ArrayOfTables) -> Outcome<Listed> {
    let mut listed = Listed::new();
    for p in packages {
        // A dependency names a Git source without the commit.
        let source = p.get("source").and_then(Item::as_str);
        let source = source.map(|s| s.split('#').next().unwrap_or(s).to_owned());
        let version = field(p, "version", "Bad lockfile version")?;
        let name = field(p, "name", "Bad lockfile name")?;
        listed
            .entry(name)
            .or_default()
            .push(Locked { version, source });
    }
    Ok(listed)
}
/// The lines that say what a package of Cargo.lock depends on.
fn dependency_lines(package: &toml_edit::Table) -> impl Iterator<Item = &str> {
    let lines = package.get("dependencies").and_then(Item::as_array);
    lines.into_iter().flatten().filter_map(|v| v.as_str())
}
/// The crate that such a line names, and its package: the line has the version
/// and the source only as far as Cargo needs them to tell packages apart.
fn named_package<'a, 'b>(
    line: &'a str,
    listed: &'b Listed,
) -> Option<(&'a str, Option<&'b Locked>)> {
    let mut fields = line.split_whitespace();
    let name = fields.next()?;
    let version = fields.next();
    let from = fields.next().map(|s| s.trim_matches(['(', ')']));
    let named: Vec<_> = listed
        .get(name)
        .into_iter()
        .flatten()
        .filter(|package| {
            version.is_none_or(|v| package.version == v)
                && from.is_none_or(|from| package.source.as_deref() == Some(from))
        })
        .collect();
    // Cargo names the source when a version has several, unless it is a folder.
    let package = match named.as_slice() {
        [package] => Some(*package),
        several => {
            let folder = several.iter().find(|p| p.source.is_none());
            folder.copied().filter(|_| version.is_some())
        }
    };
    Some((name, package))
}
/// The versions the lockfile lists for each member, by the member's name and
/// version and the crate's name.
pub fn locked_versions(lock: &DocumentMut) -> Outcome<LockedVersions> {
    let mut locked = LockedVersions::new();
    let Some(packages) = lock.get("package").and_then(Item::as_array_of_tables) else {
        return Ok(locked);
    };
    let known = listed(packages)?;
    for p in packages.iter().filter(|p| !p.contains_key("source")) {
        for line in dependency_lines(p) {
            let Some((name, Some(package))) = named_package(line, &known) else {
                continue;
            };
            let key = (
                field(p, "name", "Bad package")?,
                field(p, "version", "Bad version")?,
                name.into(),
            );
            locked
                .entry(key)
                .or_default()
                .insert(Locked::clone(package));
        }
    }
    Ok(locked)
}

/// Whether the requirement admits the version. An unreadable one admits none.
pub fn admits(requirement: &str, version: &semver::Version) -> bool {
    semver::VersionReq::parse(requirement).is_ok_and(|r| r.matches(version))
}

/// The versions in a list joined with `, ` that the requirement admits. Without
/// the dependency graph an entry's list may hold versions of the member's others.
pub fn admitted(requirement: &str, versions: &str) -> Vec<semver::Version> {
    versions
        .split(", ")
        .filter_map(|v| semver::Version::parse(v).ok())
        .filter(|v| admits(requirement, v))
        .collect()
}

/// Whether Cargo treats the two versions as compatible, so it keeps only one.
pub fn same_line(a: &semver::Version, b: &semver::Version) -> bool {
    a.major == b.major && (a.major > 0 || a.minor == b.minor && (a.minor > 0 || a.patch == b.patch))
}

/// Whether every version the requirement admits is on one compatibility line
/// with this one, which it admits. A requirement is one interval, so it is
/// enough that it excludes the first version of the next line and the last of
/// the line before. An unreadable requirement is not on one line, nor is a list
/// that names a pre-release: it admits only some of those.
pub fn on_one_line(requirement: &str, v: &semver::Version) -> bool {
    let Ok(requirement) = semver::VersionReq::parse(requirement) else {
        return false;
    };
    let parts = &requirement.comparators;
    if parts.len() > 1 && parts.iter().any(|c| !c.pre.is_empty()) {
        return false;
    }
    let at = semver::Version::new;
    // The parts come from a file, so the next one may not exist.
    let next = match (v.major, v.minor) {
        (0, 0) => v.patch.checked_add(1).map(|patch| at(0, 0, patch)),
        (0, minor) => minor.checked_add(1).map(|minor| at(0, minor, 0)),
        (major, _) => major.checked_add(1).map(|major| at(major, 0, 0)),
    };
    let before = match (v.major, v.minor, v.patch) {
        (0, 0, 0) => None,
        (0, 0, patch) => Some(at(0, 0, patch - 1)),
        (0, minor, _) => Some(at(0, minor - 1, u64::MAX)),
        (major, ..) => Some(at(major - 1, u64::MAX, u64::MAX)),
    };
    requirement.matches(v)
        && next.is_some_and(|next| !requirement.matches(&next))
        && before.is_none_or(|before| !requirement.matches(&before))
}

/// The crates.io versions of `name` in the lockfile.
pub fn locked(lock: &DocumentMut, name: &str) -> Vec<semver::Version> {
    packages_named(lock, name, |source| source == Some(REGISTRY))
}
/// The versions of `name` in the lockfile, from any source.
pub fn locked_anywhere(lock: &DocumentMut, name: &str) -> Vec<semver::Version> {
    packages_named(lock, name, |_| true)
}
/// Whether Cargo.lock lists a version of `name` from another source than
/// crates.io that the requirement admits.
pub fn other_source_fits(lock: &DocumentMut, name: &str, requirement: &str) -> bool {
    let others = packages_named(lock, name, |source| source != Some(REGISTRY));
    others.iter().any(|v| admits(requirement, v))
}
fn packages_named(
    lock: &DocumentMut,
    name: &str,
    from: impl Fn(Option<&str>) -> bool,
) -> Vec<semver::Version> {
    let packages = lock.get("package").and_then(Item::as_array_of_tables);
    packages
        .into_iter()
        .flat_map(|packages| packages.iter())
        .filter(|p| {
            from(p.get("source").and_then(Item::as_str))
                && p.get("name").and_then(Item::as_str) == Some(name)
        })
        .filter_map(|p| p.get("version").and_then(Item::as_str))
        .filter_map(|v| semver::Version::parse(v).ok())
        .collect()
}

/// The patches that can replace a crate when Cargo resolves next.
pub struct Patches {
    /// The root manifest names the crate under `[patch]`, for any source.
    pub named: bool,
    /// The versions Cargo.lock lists as patches that no package uses.
    pub unused: Vec<String>,
}
/// Finds the patches of the crate. One that is only in Cargo's configuration file
/// is not seen until Cargo.lock lists it. A change can then apply at once, and
/// when Cargo keeps another version the check after it fails and every file is
/// restored.
pub fn patched(info: &Workspace, name: &str) -> Outcome<Patches> {
    let root = parse(&info.files[ROOT])?;
    let sources = root.get("patch").and_then(Item::as_table_like);
    let named = sources
        .into_iter()
        .flat_map(|sources| sources.iter())
        .filter_map(|(_, crates)| crates.as_table_like())
        .flat_map(|crates| crates.iter())
        .any(|(key, entry)| {
            key == name || entry.get("package").and_then(Item::as_str) == Some(name)
        });
    let lock = info.lockfile()?;
    let unused = lock.and_then(|lock| lock.get("patch")?.get("unused")?.as_array_of_tables());
    let unused = unused.into_iter().flat_map(|unused| unused.iter());
    let text = |p: &toml_edit::Table, key| Some(p.get(key)?.as_str()?.to_owned());
    let unused = unused
        .filter(|p| text(p, "name").as_deref() == Some(name))
        .map(|p| text(p, "version").unwrap_or_default());
    Ok(Patches {
        named,
        unused: unused.collect(),
    })
}

/// Cargo.lock of these files, parsed on first use. An unreadable one is not kept,
/// so it fails only where it is needed.
fn parsed_once<'a>(
    kept: &'a OnceCell<DocumentMut>,
    files: &BTreeMap<String, String>,
) -> Outcome<Option<&'a DocumentMut>> {
    let Some(text) = files.get(LOCK) else {
        return Ok(None);
    };
    if let Some(lock) = kept.get() {
        return Ok(Some(lock));
    }
    let lock = parse(text)?;
    Ok(Some(kept.get_or_init(|| lock)))
}

fn package_authors(packages: &[Package]) -> BTreeMap<String, Vec<String>> {
    let mut authors = BTreeMap::new();
    for package in packages {
        let source = match package.source.as_deref() {
            Some(REGISTRY) => "registry",
            Some(_) if git(&package.source) => "git",
            _ => "local",
        };
        let key = format!("{source}:{}@{}", package.name, package.version);
        let mut seen = BTreeSet::new();
        let names = package
            .authors
            .iter()
            .filter_map(|raw| display_name(raw))
            .filter(|name| seen.insert(*name))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        authors
            .entry(key)
            .and_modify(|previous: &mut Vec<String>| {
                if *previous != names {
                    previous.clear();
                }
            })
            .or_insert(names);
    }
    authors.retain(|_, names| !names.is_empty());
    authors
}

impl Workspace {
    pub fn audit(&self, project: &host::Project) -> Option<BTreeMap<String, Vec<String>>> {
        let lock = self.files.get(LOCK)?;
        let cmd = host::Command::new("cargo").args([
            "audit",
            "--no-fetch",
            "--no-yanked",
            "--json",
            "--file",
            "-",
        ]);
        let output = host::run_captured(&cmd, Some(project), Some(lock), None).ok()?;
        let report: Value = serde_json::from_str(&output.stdout).ok()?;
        let findings = report["vulnerabilities"]["list"].as_array()?;
        if report["vulnerabilities"]["count"].as_u64()? != findings.len() as u64
            || !(output.status == Some(0) || output.status == Some(1) && !findings.is_empty())
        {
            return None;
        }
        let mut audit = BTreeMap::<String, Vec<String>>::new();
        for finding in findings {
            let package = &finding["package"];
            if package["source"] != REGISTRY {
                continue;
            }
            let name = package["name"].as_str()?;
            let version = package["version"].as_str()?;
            let id = finding["advisory"]["id"].as_str()?;
            let title = finding["advisory"]["title"].as_str()?;
            audit
                .entry(format!("{name}@{version}"))
                .or_default()
                .push(format!("{id} · {title}"));
        }
        Some(audit)
    }

    /// Cargo.lock as it was loaded, when there is one.
    pub fn lockfile(&self) -> Outcome<Option<&DocumentMut>> {
        parsed_once(&self.lock, &self.files)
    }

    /// Whether a package that is no member depends on this crates.io version. It
    /// reads Cargo.lock, so it knows without a graph. A line that names no single
    /// package counts. A folder outside the workspace is no member: like one, it
    /// has no source, but not the name and version of one.
    pub fn dependencies_use(&self, name: &str, version: &semver::Version) -> Outcome<bool> {
        let lock = self.lockfile()?;
        let packages = lock.and_then(|lock| lock.get("package")?.as_array_of_tables());
        let Some(packages) = packages else {
            return Ok(false);
        };
        let known = listed(packages)?;
        let member = |p: &toml_edit::Table| {
            let text = |key| p.get(key).and_then(Item::as_str);
            let version = text("name").and_then(|name| self.member_versions.get(name));
            !p.contains_key("source") && version.map(String::as_str) == text("version")
        };
        let mut lines = packages
            .iter()
            .filter(|p| !member(p))
            .flat_map(dependency_lines)
            .filter_map(|line| named_package(line, &known));
        let version = version.to_string();
        Ok(lines.any(|(named, package)| {
            named == name && package.is_none_or(|p| p.registry() && p.version == version)
        }))
    }

    /// Whether a crate outside the workspace depends on one of these versions.
    pub fn used_by_dependencies(&self, name: &str, versions: &[semver::Version]) -> bool {
        self.transitive.iter().any(|d| {
            d["name"] == name
                && d["registry"] == true
                && versions.iter().any(|v| d["version"] == v.to_string())
        })
    }

    /// The crates.io versions of `name` that crates outside the workspace depend on,
    /// when the graph is known.
    pub fn dependencies_versions(&self, name: &str) -> Option<BTreeSet<String>> {
        let uses = self.transitive.iter();
        let uses = uses.filter(|d| d["name"] == name && d["registry"] == true);
        let versions = uses.filter_map(|d| Some(d["version"].as_str()?.to_owned()));
        self.resolved.then(|| versions.collect())
    }

    pub fn candidates(&self) -> impl Iterator<Item = &Dependency> {
        self.deps
            .iter()
            .filter(|d| d.registry && !d.version.is_empty() && !d.version.contains(','))
    }
    pub fn load(project: &host::Project) -> Outcome<Self> {
        let mut args = words(&["metadata", "--format-version", "1", "--frozen"]);
        let out = cargo(project, &args).or_else(|_| {
            args.push("--no-deps".into());
            cargo(project, &args)
        })?;
        let meta: Metadata = serde_json::from_str(&out.stdout)
            .map_err(|e| format!("Invalid Cargo metadata. {e}"))?;
        let project_root = project.root().map_err(explain)?;
        let root = normalize(&project_root);
        if root != normalize(&meta.workspace_root) {
            return Err(format!(
                "Open the Cargo workspace root at {}",
                meta.workspace_root
            ));
        }
        let packages: BTreeMap<_, _> = meta.packages.iter().map(|p| (&p.id, p)).collect();
        let package = |id: &String| packages.get(id).copied().ok_or("Missing Cargo package");
        let nodes: BTreeMap<_, _> = meta
            .resolve
            .iter()
            .flat_map(|g| &g.nodes)
            .map(|n| (&n.id, &n.deps))
            .collect();
        let mut files = BTreeMap::from([(ROOT.into(), disk_text(project, ROOT)?)]);
        if project.exists(LOCK).map_err(explain)? {
            files.insert(LOCK.into(), disk_text(project, LOCK)?);
        }
        // Read only when the graph gives a crates.io entry no version.
        let lock = OnceCell::new();
        let mut locked = None;
        let mut members = BTreeMap::new();
        let mut member_versions = BTreeMap::new();
        let mut deps = vec![];
        let mut owners: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for id in &meta.workspace_members {
            let p = package(id)?;
            let path = relative(&root, &p.manifest_path)?;
            members.insert(p.name.clone(), path.clone());
            member_versions.insert(p.name.clone(), p.version.clone());
            if !files.contains_key(&path) {
                files.insert(path.clone(), disk_text(project, &path)?);
            }
            let doc = parse(&files[&path])?;
            for d in &p.dependencies {
                let key = d.rename.as_ref().unwrap_or(&d.name);
                let kind = d.kind.as_deref().unwrap_or("normal");
                let section = section(kind)?;
                let table = match &d.target {
                    Some(t) => doc.get("target").and_then(|v| v.get(t)),
                    None => Some(doc.as_item()),
                };
                let spec = table
                    .and_then(|t| t.get(section).or_else(|| t.get(section.replace('-', "_"))))
                    .and_then(|v| v.get(key));
                let registry = d.source.as_deref() == Some(REGISTRY);
                let mut versions = BTreeSet::new();
                for edge in nodes.get(id).into_iter().flat_map(|v| v.iter()) {
                    let dep = package(&edge.pkg)?;
                    if dep.name == d.name
                        && edge
                            .dep_kinds
                            .iter()
                            .any(|k| k.kind == d.kind && k.target == d.target)
                    {
                        versions.insert(dep.version.clone());
                    }
                }
                if registry
                    && versions.is_empty()
                    && let Some(lock) = parsed_once(&lock, &files)?
                {
                    if locked.is_none() {
                        locked = Some(locked_versions(lock)?);
                    }
                    let key = (p.name.clone(), p.version.clone(), d.name.clone());
                    if let Some(found) = locked.as_ref().and_then(|locked| locked.get(&key)) {
                        // The lockfile lists a member's versions, not the entries that use them.
                        let listed = found.iter().filter(|p| p.registry());
                        let listed: BTreeSet<_> = listed.map(|p| p.version.clone()).collect();
                        let fits = |v: &&String| {
                            semver::Version::parse(v).is_ok_and(|v| admits(&d.req, &v))
                        };
                        versions.extend(listed.iter().filter(fits).cloned());
                        if versions.is_empty() {
                            versions = listed;
                        }
                    }
                }
                deps.push(Dependency {
                    name: d.name.clone(),
                    key: key.clone(),
                    kind: kind.into(),
                    member: p.name.clone(),
                    req: d.req.clone(),
                    version: versions.into_iter().collect::<Vec<_>>().join(", "),
                    shared: spec.is_some_and(inherits),
                    registry,
                    source: d.source.clone(),
                    git: git(&d.source),
                    features: d.features.clone(),
                    defaults: d.uses_default_features,
                    target: d.target.clone(),
                    optional: d.optional,
                });
            }
            let mut stack = vec![id];
            while let Some(node) = stack.pop() {
                if owners.entry(node).or_default().insert(&p.name)
                    && let Some(edges) = nodes.get(node)
                {
                    stack.extend(edges.iter().map(|e| &e.pkg));
                }
            }
        }
        let mut transitive = vec![];
        for (id, edges) in &nodes {
            if meta.workspace_members.contains(id) {
                continue;
            }
            let parent = &package(id)?.name;
            for edge in *edges {
                let p = package(&edge.pkg)?;
                transitive.push(json!({"name":p.name,"version":p.version,"parent":parent,
                    "registry":p.source.as_deref()==Some(REGISTRY),"git":git(&p.source),"members":owners.get(id).cloned().unwrap_or_default()}));
            }
        }
        let manifest = parse(&files[ROOT])?;
        let mut info = Self {
            member_versions,
            members,
            deps,
            transitive,
            authors: package_authors(&meta.packages),
            files,
            lock,
            root: project_root,
            resolved: !nodes.is_empty(),
            has_workspace: manifest.contains_key("workspace"),
            workspace_deps: vec![],
            workspace_versions: BTreeMap::new(),
        };
        if let Some(table) = manifest
            .get("workspace")
            .and_then(|w| w.get("dependencies"))
            .and_then(Item::as_table_like)
        {
            for (key, spec) in table.iter() {
                info.declare(key, spec);
            }
        }
        Ok(info)
    }

    fn declare(&mut self, key: &str, spec: &Item) {
        let name = spec.get("package").and_then(Item::as_str).unwrap_or(key);
        let mut protected = BTreeMap::new();
        let mut inheritors = BTreeSet::new();
        let mut versions = BTreeSet::new();
        if self.members.contains_key(name) {
            protected.insert(name.into(), "Self");
        }
        for d in &self.deps {
            if d.shared && d.key == key {
                inheritors.insert(d.member.clone());
                if !d.version.is_empty() {
                    versions.extend(d.version.split(", "));
                }
                if d.optional || d.kind != "normal" || d.target.is_some() {
                    protected.insert(d.member.clone(), "Edit in manifest");
                }
            } else if d.key == key || d.name == name {
                protected.insert(d.member.clone(), if d.shared { "Alias" } else { "Direct" });
            }
        }
        let req = spec
            .as_str()
            .or_else(|| spec.get("version").and_then(Item::as_str));
        self.workspace_versions
            .insert(key.into(), req.map(str::to_owned));
        let git = spec.get("git").is_some();
        let local = spec.get("path").is_some();
        self.workspace_deps.push(Declaration {
            key: key.into(),
            name: name.into(),
            inheritors,
            protected,
            shared: true,
            git,
            registry: !git
                && !local
                && spec.get("registry").is_none()
                && spec.get("registry-index").is_none(),
            req: req
                .unwrap_or(if local {
                    "Local"
                } else if git {
                    "Git"
                } else {
                    "*"
                })
                .into(),
            version: versions.into_iter().collect::<Vec<_>>().join(", "),
            defaults: spec
                .get("default-features")
                .and_then(Item::as_bool)
                .unwrap_or(true),
            features: spec
                .get("features")
                .and_then(Item::as_array)
                .into_iter()
                .flatten()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect(),
        });
    }
}
pub fn inherits(spec: &Item) -> bool {
    spec.get("workspace").and_then(Item::as_bool) == Some(true)
}
