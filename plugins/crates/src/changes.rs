use super::*;
use serde::Deserialize;
use std::cmp::Ordering;
use toml_edit::{DocumentMut, InlineTable, Item, Table, TableLike};
use workspace::{
    Declaration, Dependency, LOCK, Locked, LockedVersions, REGISTRY, ROOT, admits, admitted,
    disk_text, inherits, locked, locked_anywhere, locked_versions, on_one_line, other_source_fits,
    parse, patched, same_line, section,
};

type Files = BTreeMap<String, String>;
#[derive(Default)]
pub struct Plan {
    token: String,
    batch: bool,
    root: String,
    before: Files,
    edits: Files,
    commands: Vec<Vec<String>>,
    /// The manifests each `cargo add` or `cargo remove` may write, by its place in
    /// `commands`. Neither the restore nor Undo covers one that is missing here.
    writes: BTreeMap<usize, Vec<String>>,
    /// What each `cargo add` or `cargo remove` has to leave in its manifest, by its
    /// place in `commands`.
    asked: BTreeMap<usize, Asked>,
    /// Entries of one crate get a new requirement. Cargo may lock another version
    /// that it admits, and of several `cargo add` only the last has to resolve.
    requirements: bool,
    /// The entries of that crate as the change leaves them, to check what Cargo locked.
    uses: Vec<Use>,
    /// The crate a change of one crate is about.
    name: String,
    /// What the change does to that crate. Without it the review opens.
    change: Option<Change>,
    /// What a fork that fits the new requirement means for the change.
    held_up: Option<HeldUp>,
    /// The change may apply without the review dialog, unless a cooldown is set.
    quick: bool,
    /// What the change may move, as it was before.
    watched: Watched,
}

/// Where an entry stands: its member, kind, target and key.
type Place = (String, String, Option<String>, String);
fn place(d: &Dependency) -> Place {
    let (member, kind) = (d.member.clone(), d.kind.clone());
    (member, kind, d.target.clone(), d.key.clone())
}
/// An entry as it was before a change.
struct WatchedEntry {
    /// What to call it.
    label: String,
    requirement: String,
    versions: String,
}
/// The versions from before a change, to say afterwards what moved.
#[derive(Default)]
struct Watched {
    entries: BTreeMap<Place, WatchedEntry>,
    /// The versions dependencies of dependencies use, when the graph is known.
    deeper: Option<BTreeSet<String>>,
    /// The review said that those move.
    said: bool,
}

/// What a change does to one crate, recorded by the code that builds it.
enum Change {
    /// Entries or members get a version that the user chose.
    Installs {
        version: String,
        entries: Vec<Entry>,
        /// The members that get the crate.
        gains: Vec<String>,
    },
    /// Members inherit a declaration with one version installed. Cargo may give
    /// them another one that the declaration admits.
    Expects {
        version: String,
        declaration: Entry,
        gains: Vec<String>,
    },
    /// The workspace root declares the crate, and nobody uses the declaration yet.
    Declares { version: String },
    /// Entries get features and keep their version.
    Stays { entries: Vec<Entry> },
    /// Members get the crate at a version that Cargo chooses.
    CargoPicks,
}
impl Change {
    /// The version the change is about.
    fn version(&self) -> Option<&str> {
        match self {
            Self::Installs { version, .. }
            | Self::Expects { version, .. }
            | Self::Declares { version } => Some(version),
            Self::Stays { .. } | Self::CargoPicks => None,
        }
    }
    fn entries(&self) -> &[Entry] {
        match self {
            Self::Installs { entries, .. } | Self::Stays { entries } => entries,
            Self::Expects { declaration, .. } => std::slice::from_ref(declaration),
            Self::Declares { .. } | Self::CargoPicks => &[],
        }
    }
    /// Whether the plan does what a change of this kind has to do.
    fn is_complete(&self, plan: &Plan) -> bool {
        match self {
            Self::Installs { entries, gains, .. } => !(entries.is_empty() && gains.is_empty()),
            Self::Expects { gains, .. } => !gains.is_empty(),
            Self::Declares { .. } => plan.commands.is_empty() && plan.edits.keys().eq([ROOT]),
            Self::Stays { entries } => !entries.is_empty(),
            Self::CargoPicks => false,
        }
    }
    /// Whether the change is about this entry. An update of a declaration is
    /// about every entry that inherits it.
    fn selects(&self, d: &Dependency) -> bool {
        match self {
            Self::Installs { entries, .. } | Self::Stays { entries } => {
                entries.iter().any(|e| e.holds(d))
            }
            Self::Expects { .. } | Self::Declares { .. } | Self::CargoPicks => false,
        }
    }
    /// The version the entries nobody selected are compared with.
    fn target(&self) -> Option<semver::Version> {
        match self {
            Self::Installs { version, .. } | Self::Expects { version, .. } => {
                semver::Version::parse(version).ok()
            }
            Self::Declares { .. } | Self::Stays { .. } | Self::CargoPicks => None,
        }
    }
    /// The installed versions on other lines that selected entries leave while
    /// they keep their requirement, so that Cargo has to be told to move them.
    fn versions_left(&self) -> BTreeSet<semver::Version> {
        let Some(new) = self.target() else {
            return BTreeSet::new();
        };
        let entries = match self {
            Self::Installs { entries, .. } => entries.as_slice(),
            Self::Expects { .. }
            | Self::Declares { .. }
            | Self::Stays { .. }
            | Self::CargoPicks => &[],
        };
        entries
            .iter()
            .filter(|e| e.rewritten.is_none())
            .flat_map(|e| admitted(&e.requirement, &e.installed))
            .filter(|v| !same_line(v, &new))
            .collect()
    }
    fn gains(&self) -> &[String] {
        match self {
            Self::Installs { gains, .. } | Self::Expects { gains, .. } => gains,
            Self::Declares { .. } | Self::Stays { .. } | Self::CargoPicks => &[],
        }
    }
}
/// Where a manifest has an entry: the table that holds the sections, the section
/// and the key. The table is empty for the manifest's own sections.
type Slot = (String, String, String);
/// The parts of an entry that a change writes. As a wish, `None` asks for nothing.
#[derive(Default, PartialEq)]
struct Spec {
    requirement: Option<String>,
    shared: bool,
    features: BTreeSet<String>,
    defaults: Option<bool>,
}
impl Spec {
    fn read(entry: &Item) -> Self {
        let shared = inherits(entry);
        let version = entry
            .as_str()
            .or_else(|| entry.get("version").and_then(Item::as_str));
        let features = entry.get("features").and_then(Item::as_array);
        let defaults = entry
            .get("default-features")
            .or_else(|| entry.get("default_features"));
        Self {
            requirement: version.map(Into::into),
            shared,
            features: features
                .into_iter()
                .flatten()
                .filter_map(|f| f.as_str().map(Into::into))
                .collect(),
            // Without a choice of its own an inherited entry follows the declaration.
            defaults: defaults
                .and_then(Item::as_bool)
                .or_else(|| (!shared).then_some(true)),
        }
    }
    /// Whether an entry has what this one asks for. It may have more features.
    fn is_met_by(&self, entry: &Self) -> bool {
        self.requirement.as_ref().is_none_or(|asked| {
            let has = entry.requirement.as_ref();
            has.is_some_and(|has| has == asked || same_requirement(has, asked))
        }) && self.shared == entry.shared
            && self.features.is_subset(&entry.features)
            && (self.defaults.is_none() || self.defaults == entry.defaults)
    }
}
/// What one command has to leave in a manifest.
struct Asked {
    path: String,
    slot: Slot,
    /// `None` when the entry has to be gone.
    spec: Option<Spec>,
    /// The entry has the requirement already, so the command may write nothing.
    holds: bool,
}
/// A `cargo add` that gives one entry its new requirement or choices.
struct Add {
    cmd: Vec<String>,
    asked: Asked,
}
impl Add {
    /// Writes the requested version and choices to an own entry, or adds one.
    fn choices(
        info: &Workspace,
        r: &Request,
        member: &str,
        d: Option<&Dependency>,
    ) -> Outcome<Self> {
        let requirement = r.requirement(d);
        let mut cmd = words(&["add"]);
        cmd.push(if r.version.is_empty() {
            r.name.clone()
        } else {
            format!("{}@{requirement}", r.name)
        });
        let defaults = match d {
            Some(d) => r.new_defaults(d),
            None => Some(r.defaults.unwrap_or(true)),
        };
        if let Some(on) = defaults {
            cmd.push(
                if on {
                    "--default-features"
                } else {
                    "--no-default-features"
                }
                .into(),
            );
        }
        if !r.features.is_empty() {
            cmd.extend(words(&["--features", &r.features.join(", ")]));
        }
        if r.kind != "normal" {
            cmd.push(format!("--{}", r.kind));
        }
        cmd.extend(words(&["-p", member]));
        let asked = Asked {
            path: info.members[member].clone(),
            slot: own_slot(&r.kind, &r.name)?,
            holds: d.is_some_and(|d| same_requirement(&d.req, &requirement)),
            spec: Some(Spec {
                requirement: (!r.version.is_empty()).then_some(requirement),
                features: r.features.iter().cloned().collect(),
                defaults,
                ..Spec::default()
            }),
        };
        Ok(Self { cmd, asked })
    }
    /// Writes `requirement` to the entry and keeps the rest of it.
    fn requirement(info: &Workspace, d: &Dependency, requirement: &str) -> Outcome<Self> {
        let mut cmd = words(&["add", &format!("{}@{requirement}", d.name)]);
        if d.kind != "normal" {
            cmd.push(format!("--{}", d.kind));
        }
        cmd.extend(words(&["-p", &d.member]));
        let asked = Asked {
            path: info.members[&d.member].clone(),
            slot: own_slot(&d.kind, &d.name)?,
            spec: Some(Spec {
                requirement: Some(requirement.into()),
                ..Spec::default()
            }),
            holds: false,
        };
        Ok(Self { cmd, asked })
    }
}
/// An entry of the crate, with the requirement it has after the change.
struct Use {
    member: String,
    /// The member's own package version.
    package: String,
    requirement: String,
    /// The change promises this entry the chosen version.
    promised: bool,
    /// The sources other than crates.io that the member names for the crate. A
    /// folder is one without a name.
    sources: BTreeSet<Option<String>>,
}
impl Use {
    /// The versions Cargo.lock lists for the member that this entry can use. A
    /// patch gives a crates.io entry a package from another source.
    ///
    /// When the member names a source of its own too and several versions fit,
    /// the packages from the sources it names belong to those entries. Cargo.lock
    /// does not say which folder a package comes from, so with a folder, or a
    /// source that has no package there, only crates.io packages count.
    ///
    /// So a member's own folder beside a patch fails when both fit, and so does
    /// another branch of the repository the patch uses. A member with two crates.io
    /// entries of the crate and a source of its own, where a patch replaces one of
    /// the two, can be judged by the version of the other. Two patches of one crate
    /// are not told apart.
    fn found(&self, name: &str, lock: &LockedVersions) -> Vec<semver::Version> {
        let key = (self.member.clone(), self.package.clone(), name.to_owned());
        let packages: Vec<_> = lock.get(&key).into_iter().flatten().collect();
        let fits = |counts: &dyn Fn(&Locked) -> bool| -> BTreeSet<_> {
            let packages = packages.iter().filter(|p| counts(p));
            packages
                .filter_map(|p| semver::Version::parse(&p.version).ok())
                .filter(|v| admits(&self.requirement, v))
                .collect()
        };
        let mut found = fits(&|_| true);
        if !self.sources.is_empty() && found.len() > 1 {
            let named = |p: &Locked, source: &Option<String>| {
                source.is_some() && repository(&p.source) == repository(source)
            };
            let mut sources = self.sources.iter();
            found = if sources.all(|s| packages.iter().any(|p| named(p, s))) {
                fits(&|p| !self.sources.iter().any(|s| named(p, s)))
            } else {
                fits(&Locked::registry)
            };
        }
        found.into_iter().collect()
    }
}

/// A source without its branch, tag or commit, which Cargo.lock writes escaped.
fn repository(source: &Option<String>) -> Option<&str> {
    source.as_deref()?.split(['?', '#']).next()
}

/// A dependency entry the user selected.
struct Entry {
    /// The member that holds it, or `None` for the workspace declaration.
    member: Option<String>,
    kind: String,
    key: String,
    requirement: String,
    installed: String,
    /// How many members inherit it, for the workspace declaration.
    inheritors: usize,
    /// The requirement written instead.
    rewritten: Option<String>,
}
impl Entry {
    fn own(d: &Dependency) -> Self {
        Self {
            member: Some(d.member.clone()),
            kind: d.kind.clone(),
            key: d.key.clone(),
            requirement: d.req.clone(),
            installed: d.version.clone(),
            inheritors: 0,
            rewritten: None,
        }
    }
    fn workspace(d: &Declaration) -> Self {
        Self {
            member: None,
            kind: "normal".into(),
            key: d.key.clone(),
            requirement: d.req.clone(),
            installed: d.version.clone(),
            inheritors: d.inheritors.len(),
            rewritten: None,
        }
    }
    fn holds(&self, d: &Dependency) -> bool {
        match &self.member {
            Some(member) => d.member == *member && d.kind == self.kind && d.key == self.key,
            None => d.shared && d.key == self.key,
        }
    }
    /// A `=` or `~` that several members share and this change replaces.
    fn shared_pin(&self) -> bool {
        self.rewritten.is_some() && self.inheritors > 1 && !operator(&self.requirement).is_empty()
    }
}

/// What a change means for an entry that nobody selected.
#[derive(Debug, PartialEq)]
enum Fate {
    Moves,
    /// Nothing makes sure that it moves with the change: Cargo can give it another
    /// version, or it does not use a crates.io package.
    MayMove,
    /// Its requirement excludes the new version. `on_line`: it uses a version on
    /// the new one's compatibility line, where Cargo keeps only one.
    Blocks {
        on_line: bool,
    },
    /// It blocked the new version, so the change writes this requirement to it.
    Updates(String),
    /// Nothing says which version it uses.
    Unclear,
}
impl Fate {
    fn needs_review(&self) -> bool {
        match self {
            Self::Moves => false,
            Self::MayMove | Self::Blocks { .. } | Self::Updates(_) | Self::Unclear => true,
        }
    }
}
type Others<'a> = Vec<(&'a Dependency, Fate)>;

/// The crates.io entries of the crate that nobody selected, in every member and
/// section, with what the change means for each. Leaves out those that are known
/// to stay: on another version than the selected ones, or on the new one, and with
/// no patch that Cargo could give them.
fn affected<'a>(info: &'a Workspace, name: &str, change: &Change) -> Outcome<Others<'a>> {
    let Some(new) = change.target() else {
        return Ok(vec![]);
    };
    let left = change.versions_left();
    let reached = |v: &semver::Version| same_line(v, &new) || left.contains(v);
    let locked = match info.lockfile()? {
        Some(lock) => locked(lock, name),
        None => vec![],
    };
    // Every version a selected entry is on, also one with a new requirement.
    let chosen: Vec<_> = change
        .entries()
        .iter()
        .flat_map(|e| admitted(&e.requirement, &e.installed))
        .collect();
    let patches = patched(info, name)?;
    let patch_fits = |requirement: &str| {
        // A patch that Cargo.lock does not know yet can have any version.
        patches.named && patches.unused.is_empty()
            || !admitted(requirement, &patches.unused.join(", ")).is_empty()
    };
    let mut others = vec![];
    for d in &info.deps {
        if d.name != name || !d.registry || change.selects(d) {
            continue;
        }
        let versions = admitted(&d.req, &d.version);
        let mut old = versions
            .iter()
            .filter(|v| reached(v) && v.cmp_precedence(&new) != Ordering::Equal)
            .peekable();
        let fate = if versions.is_empty() {
            Fate::Unclear
        } else if old.peek().is_none() {
            let free = versions.iter().any(|v| chosen.contains(v))
                && admits(&d.req, &new)
                && !versions.iter().any(|v| v.cmp_precedence(&new).is_eq());
            if !free && !patch_fits(&d.req) {
                continue;
            }
            Fate::MayMove
        } else if !admits(&d.req, &new) {
            Fate::Blocks {
                on_line: old.any(|v| same_line(v, &new)),
            }
        } else if !matches!(change, Change::Expects { .. })
            && versions
                .iter()
                .all(|v| locked.contains(v) && on_one_line(&d.req, v))
        {
            Fate::Moves
        } else {
            Fate::MayMove
        };
        others.push((d, fate));
    }
    Ok(others)
}

/// A change that Cargo refuses as it is: a fork fits the new requirement, so
/// Cargo does not unlock the crates.io package that something else holds.
struct HeldUp {
    /// The crates.io version that is in the way.
    from: semver::Version,
    /// Every entry on it admits the new one, so `cargo update` can move it first.
    moves: bool,
    /// Who stays on it, when Cargo may refuse all the same.
    stays: Option<String>,
}

/// Decides whether the crates.io package has to move before anything else. That
/// is so when each new requirement fits a package that is there, a fork or the
/// old version, one of them does not fit the old version, and something that the
/// change does not rewrite stays on it. What a dependency of another crate needs
/// is not known, so Cargo may refuse then. The pins that the change takes along
/// have to be among `others` already.
fn first_step(
    info: &Workspace,
    name: &str,
    change: &Change,
    others: &Others,
) -> Outcome<Option<HeldUp>> {
    let Change::Installs {
        version,
        entries,
        gains,
    } = change
    else {
        return Ok(None);
    };
    let (Some(new), Some(lock)) = (change.target(), info.lockfile()?) else {
        return Ok(None);
    };
    let Some(old) = locked(lock, name).into_iter().find(|v| same_line(v, &new)) else {
        return Ok(None);
    };
    let updated = |d: &Dependency| {
        others.iter().find_map(|(other, fate)| match fate {
            Fate::Updates(requirement) if std::ptr::eq(*other, d) => Some(requirement),
            _ => None,
        })
    };
    let mut written: Vec<_> = entries.iter().filter_map(|e| e.rewritten.clone()).collect();
    written.extend(others.iter().filter_map(|(d, _)| updated(d).cloned()));
    written.extend((!gains.is_empty()).then(|| format!("={version}")));
    let fits = |r: &String| admits(r, &old) || other_source_fits(lock, name, r);
    if old.cmp_precedence(&new).is_eq()
        || !written.iter().all(fits)
        || written.iter().all(|r| admits(r, &old))
    {
        return Ok(None);
    }
    let mut moves = true;
    let mut stays = BTreeSet::new();
    for d in &info.deps {
        if d.name != name || !d.registry || !admitted(&d.req, &d.version).contains(&old) {
            continue;
        }
        let selected = entries.iter().find(|e| e.holds(d));
        let rewritten = selected.and_then(|e| e.rewritten.as_ref());
        // The root manifest is written before the first command, an own entry later.
        moves &= admits(rewritten.filter(|_| d.shared).unwrap_or(&d.req), &new);
        // A member that gets the crate finds every entry as it is now.
        if !gains.is_empty() || rewritten.or(updated(d)).is_none() {
            stays.insert(d.member.as_str());
        }
    }
    let dependencies = info.dependencies_use(name, &old)?;
    if stays.is_empty() && !dependencies {
        return Ok(None);
    }
    let stays: Vec<_> = stays.into_iter().collect();
    let who = match stays.as_slice() {
        // An entry that can move does not stand in the way.
        members if moves || members.is_empty() => "a dependency of another crate stays".into(),
        [member] => format!("{member} stays"),
        members => format!("{} stay", members.join(", ")),
    };
    Ok(Some(HeldUp {
        from: old,
        moves,
        stays: (!moves || dependencies).then_some(who),
    }))
}

/// Every crates.io entry of the crate as the change leaves it, when the change
/// promises a version.
fn uses(info: &Workspace, name: &str, change: Option<&Change>, others: &Others) -> Vec<Use> {
    let (version, entries, gains) = match change {
        Some(Change::Installs {
            version,
            entries,
            gains,
        }) => (version, entries, gains),
        Some(
            Change::Expects { .. }
            | Change::Declares { .. }
            | Change::Stays { .. }
            | Change::CargoPicks,
        )
        | None => return vec![],
    };
    let one = |member: &String, requirement: &str, promised| Use {
        member: member.clone(),
        package: info.member_versions[member].clone(),
        requirement: requirement.into(),
        promised,
        sources: info
            .deps
            .iter()
            .filter(|d| d.name == name && d.member == *member && !d.registry)
            .map(|d| d.source.clone())
            .collect(),
    };
    let old = info.deps.iter().filter(|d| d.name == name && d.registry);
    old.map(|d| {
        let selected = entries.iter().find(|e| e.holds(d));
        let updated = others.iter().find_map(|(other, fate)| match fate {
            Fate::Updates(requirement) if std::ptr::eq(*other, d) => Some(requirement),
            _ => None,
        });
        let new = selected.and_then(|e| e.rewritten.as_ref()).or(updated);
        one(&d.member, new.unwrap_or(&d.req), selected.is_some())
    })
    .chain(
        gains
            .iter()
            .map(|member| one(member, &format!("={version}"), true)),
    )
    .collect()
}

/// Refuses to add a crate whose name one of the members already uses for
/// something else. Cargo looks at the key of an entry, not at the crate. So the
/// key needs one source in all sections and target tables, and `cargo add` would
/// change the entry of another crate that has the key in the section it writes.
/// An inherited entry carries the source of its declaration.
fn own_source(info: &Workspace, members: &[String], name: &str, kind: &str) -> Outcome<()> {
    let taken = info.deps.iter().filter(|d| d.key == name);
    let taken: Vec<_> = taken.filter(|d| members.contains(&d.member)).collect();
    if let Some(d) = taken.iter().find(|d| !d.registry) {
        return Err(format!(
            "{} already has {name} from another source in {}. Cargo needs one source for a name.",
            d.member,
            section(&d.kind)?
        ));
    }
    let another = |d: &Dependency| d.name != name && d.kind == kind && d.target.is_none();
    if taken.into_iter().any(another) {
        return Err(format!("{name} already exists in [{}]", section(kind)?));
    }
    Ok(())
}

/// Gives the new version to each member's own entry that blocks it on the new
/// version's line. The others stay: another file has to change, or the new
/// requirement could take the entry to another major version.
fn take_along(info: &Workspace, version: &str, others: &mut Others) -> Outcome<Vec<Add>> {
    let mut adds = vec![];
    for (d, fate) in others {
        let own = !d.shared && d.target.is_none() && d.key == d.name;
        if own && *fate == (Fate::Blocks { on_line: true }) {
            let requirement = format!("{}{version}", operator(&d.req));
            adds.push(Add::requirement(info, d, &requirement)?);
            *fate = Fate::Updates(requirement);
        }
    }
    Ok(adds)
}

/// A member change that only the workspace declaration can make.
pub const SHARED_REQUIREMENT: &str = "Change this shared requirement in the workspace Cargo.toml.";
const TARGET: &str = "Edit target-specific dependencies in Cargo.toml";
const REPLACE: &str = "Cannot replace a path, Git or renamed dependency";
pub const EXPIRED: &str = "This preview expired. Preview the changes again.";

#[derive(Deserialize, Default)]
#[serde(default)]
struct Request {
    action: String,
    name: String,
    key: Option<String>,
    kind: String,
    destination: Option<String>,
    members: Vec<String>,
    version: String,
    features: Vec<String>,
    defaults: Option<bool>,
    changes: BTreeMap<String, bool>,
    scope: Option<String>,
    specs: Vec<String>,
}
#[derive(Default)]
struct Review<'a> {
    title: String,
    summary: String,
    inheritors: BTreeSet<String>,
    /// The change puts the crate into members, rather than update it there.
    installs: bool,
    /// What the change means for the entries nobody selected.
    others: Others<'a>,
    confirmation: Option<&'static str>,
}

fn diff(before: &Files, after: &Files) -> String {
    let mut paths: Vec<_> = after.keys().collect();
    paths.sort_by_key(|p| p.as_str() != ROOT);
    let mut result = String::new();
    for path in paths {
        let old = before.get(path).map(String::as_str).unwrap_or_default();
        let new = &after[path];
        if old != new {
            result.push_str(
                &similar::TextDiff::from_lines(old, new)
                    .unified_diff()
                    .header(path, path)
                    .missing_newline_hint(false)
                    .to_string(),
            );
            if !result.ends_with('\n') {
                result.push('\n');
            }
        }
    }
    result
}

pub fn preview(project: &host::Project, msg: Value, sequence: u64) -> Outcome<(Plan, Value)> {
    let req: Request = serde_json::from_value(msg).map_err(|e| e.to_string())?;
    let batch = req.action == "updateAll";
    if batch && Cooldown::read()?.is_some() {
        return Err("Update all is disabled during a release cooldown.".into());
    }
    let info = Workspace::load(project)?;
    for (path, text) in &info.files {
        check_saved(project, path, text)?;
    }
    let mut plan = Plan {
        batch,
        token: format!("{sequence:032x}"),
        ..Default::default()
    };
    let mut review = Review::default();
    match req.action.as_str() {
        "updateAll" => plan.batch(&info, &req, &mut review)?,
        "membership" => plan.membership(&info, &req, &mut review)?,
        _ => plan.dependency(&info, &req, &mut review)?,
    }
    plan.judge(&info, &review.others)?;
    plan.describe(&info, &mut review)?;
    plan.uses = uses(&info, &plan.name, plan.change.as_ref(), &review.others);
    let mut output = vec![];
    if !plan.edits.is_empty() {
        output.push(diff(&info.files, &plan.edits));
        if plan.edits.keys().any(|p| p != ROOT)
            || req.action != "add"
            || req.destination.as_deref() != Some("root")
        {
            plan.commands
                .push(words(&["tree", "--workspace", "--depth", "0"]));
        }
    }
    // The review says already that Cargo may refuse this one.
    let unsure = plan.held_up.as_ref();
    let unsure = unsure.is_some_and(|h| h.moves && h.stays.is_some());
    for (place, cmd) in plan.commands.iter().enumerate() {
        output.push(format!("$ cargo {}", cmd.join(" ")));
        if plan.edits.is_empty() && !(unsure && place == 0) {
            let mut args = cmd.clone();
            args.push("--dry-run".into());
            output.push(cargo(project, &args)?.stderr.trim().to_owned());
        }
    }
    if plan.requirements
        && let Some(change) = &plan.change
        && let Some(version) = change.version()
    {
        let (name, lock) = (&plan.name, info.lockfile()?);
        output.push(format!("$ cargo update -p {name} --precise {version}"));
        for old in change.versions_left() {
            let spec = package_spec(lock, name, &old.to_string());
            output.push(format!("$ cargo update -p {spec} --precise {version}"));
        }
    }
    let names: BTreeMap<_, _> = info.members.iter().map(|(m, p)| (p, m.as_str())).collect();
    let files: BTreeMap<_, _> = plan
        .edits
        .keys()
        .map(|p| (p, names.get(p).copied().unwrap_or("")))
        .collect();
    let reply = json!({"token":plan.token,"summary":review.summary,"title":review.title,"inheritors":review.inheritors,
        "confirmation":review.confirmation,"files":files,"preview":output.join("\n"),
        "quick":plan.skips_review()});
    plan.before = info.files;
    plan.root = info.root;
    Ok((plan, reply))
}

impl Plan {
    pub fn is_for(&self, root: &str) -> bool {
        self.root == root
    }
    fn edit(
        &mut self,
        info: &Workspace,
        path: &str,
        change: impl FnOnce(&mut DocumentMut) -> Outcome<bool>,
    ) -> Outcome<()> {
        let original = self.edits.get(path).unwrap_or(&info.files[path]);
        let mut doc = parse(original)?;
        if change(&mut doc)? {
            let mut text = doc.to_string();
            if original.contains("\r\n") {
                text = text.replace("\r\n", "\n").replace('\n', "\r\n");
            }
            parse(&text)?;
            self.edits.insert(path.into(), text);
        }
        Ok(())
    }

    fn batch(&mut self, info: &Workspace, r: &Request, review: &mut Review) -> Outcome<()> {
        let scope = r.scope.as_deref().ok_or("Missing scope")?;
        let allowed: BTreeMap<_, _> = info
            .candidates()
            .filter(|d| {
                scope.is_empty() || d.member == scope || (scope == ":workspace" && d.shared)
            })
            .map(|d| (format!("{}@{}", d.name, d.version), d))
            .collect();
        let lock = info.lockfile()?;
        if r.specs.is_empty() || lock.is_none() {
            return Err("Choose available updates with a lockfile.".into());
        }
        let mut cmd = words(&["update"]);
        let mut seen = BTreeSet::new();
        for spec in &r.specs {
            let d = allowed
                .get(spec)
                .ok_or("Dependencies changed. Refresh and preview again.")?;
            if seen.insert(spec) {
                let spec = package_spec(lock, &d.name, &d.version);
                cmd.extend(words(&["-p", &spec]));
            }
        }
        self.commands.push(cmd);
        review.title = "Update workspace lockfile".into();
        review.summary="Update Cargo.lock within existing Cargo.toml requirements. Pinned versions may stay unchanged.".into();
        if info.has_workspace {
            review
                .summary
                .push_str(" Other members share this lockfile.");
        }
        Ok(())
    }

    fn membership(&mut self, info: &Workspace, r: &Request, review: &mut Review) -> Outcome<()> {
        let key = identifier(r.key.as_deref().unwrap_or_default())?;
        let decl = info
            .workspace_deps
            .iter()
            .find(|d| d.key == key && d.name == r.name && !r.changes.is_empty())
            .ok_or("Choose a workspace declaration and members to change.")?;
        review.title = format!("Change members for {key}");
        review.summary = format!("Keep {key} in [workspace.dependencies].");
        for (member, enable) in &r.changes {
            let path = info.members.get(member).ok_or("Unknown member")?;
            if decl.protected.contains_key(member) || decl.inheritors.contains(member) == *enable {
                return Err(format!(
                    "Cannot change {member}. Refresh and check its declaration."
                ));
            }
            self.edit(info, path, |doc| {
                if *enable {
                    let mut fields = InlineTable::new();
                    fields.insert("workspace", true.into());
                    insert(doc.as_item_mut(), "dependencies", key, fields)?;
                } else if !remove(doc.as_item_mut(), "dependencies", key, true) {
                    return Err(format!("{key} is not inherited"));
                }
                Ok(true)
            })?;
            review.summary.push_str(&format!(
                " {} {member}.",
                if *enable { "Add to" } else { "Remove from" }
            ));
        }
        Ok(())
    }

    fn remove_workspace(
        &mut self,
        info: &Workspace,
        key: &str,
        review: &mut Review,
    ) -> Outcome<()> {
        self.edit(info, ROOT, |doc| {
            let ws = doc.get_mut("workspace").ok_or("Missing workspace")?;
            if !remove(ws, "dependencies", key, false) {
                return Err("Missing workspace declaration".into());
            }
            if let Some(table) = ws.as_table_mut()
                && table.is_empty()
            {
                table.set_implicit(false);
            }
            Ok(true)
        })?;
        for (member, path) in &info.members {
            self.edit(info, path, |doc| {
                let mut changed = remove_uses(doc.as_item_mut(), key);
                if let Some(targets) = doc.get_mut("target").and_then(Item::as_table_like_mut) {
                    for (_, target) in targets.iter_mut() {
                        changed |= remove_uses(target, key);
                    }
                }
                if changed {
                    review.inheritors.insert(member.clone());
                }
                Ok(changed)
            })?;
        }
        review.title = format!("Remove {key} from workspace?");
        review.confirmation = Some("Remove from workspace");
        let count = review.inheritors.len();
        review.summary = match count {
            0 => "No members inherit this declaration.".into(),
            1 => "Removes the shared declaration and one inherited use.".into(),
            n => format!("Removes the shared declaration and inherited uses in {n} members."),
        };
        review
            .summary
            .push_str(" Direct dependencies stay unchanged. Cargo may update Cargo.lock.");
        Ok(())
    }

    /// Records what the change does, and finds what that means for the rest.
    fn record<'a>(
        &mut self,
        info: &'a Workspace,
        change: Change,
        review: &mut Review<'a>,
    ) -> Outcome<()> {
        review.others = affected(info, &self.name, &change)?;
        self.change = Some(change);
        Ok(())
    }

    fn dependency<'a>(
        &mut self,
        info: &'a Workspace,
        r: &Request,
        review: &mut Review<'a>,
    ) -> Outcome<()> {
        let name = identifier(&r.name)?;
        let version = &r.version;
        let action = r.action.as_str();
        let section = section(&r.kind)?;
        if !version.is_empty() {
            semver::Version::parse(version).map_err(|_| "Invalid version")?;
        }
        if r.features.iter().any(|f| {
            f.is_empty()
                || f.starts_with(['-', '.', '+'])
                || !f
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
        }) {
            return Err("Invalid feature".into());
        }
        let destination = r.destination.as_deref().unwrap_or("member");
        let key = r.key.as_deref().unwrap_or(name);
        // A member entry is always written under the crate's own name.
        let declaration = info.workspace_deps.iter().find(|d| {
            if destination == "root" {
                d.key == key && d.name == name
            } else {
                d.key == name
            }
        });
        self.name = name.into();
        review.installs = action == "add";
        let verb = match action {
            "update" | "upgrade" => "Update",
            "add" if version.is_empty() => "Configure",
            "add" => "Add",
            "remove" => "Remove",
            _ => return Err("Unknown action".into()),
        };
        review.title = format!("{verb} {name}");
        if !version.is_empty() {
            review.title.push_str(&format!(" · {version}"));
        }
        if destination == "root" {
            if !info.has_workspace || !r.members.is_empty() || r.kind != "normal" {
                return Err("Workspace actions require the workspace root only".into());
            }
            match (action, declaration, version.is_empty()) {
                ("remove", Some(_), true) => return self.remove_workspace(info, key, review),
                ("add", None, false) if key == name => {
                    self.add_root(info, name, r.fields(false))?;
                    review.summary =
                        "Declare at the workspace root only. No members will opt in.".into();
                    let version = version.clone();
                    self.record(info, Change::Declares { version }, review)?;
                }
                ("update", Some(d), false)
                    if d.registry
                        && !d.inheritors.is_empty()
                        && !d.version.is_empty()
                        && !d.version.contains(',') =>
                {
                    let rewritten = new_requirement(&d.req, version)?;
                    let inheritors: Vec<_> = d.inheritors.iter().map(String::as_str).collect();
                    let lock = format!("Cargo.lock for {}.", inheritors.join(", "));
                    review.summary = match &rewritten {
                        Some(new) => format!(
                            "Change the workspace requirement of {name} from {} to {new} and update {lock}",
                            d.req
                        ),
                        None => format!("Update {lock}"),
                    };
                    let entry = Entry {
                        rewritten: rewritten.clone(),
                        ..Entry::workspace(d)
                    };
                    let change = Change::Installs {
                        version: version.clone(),
                        entries: vec![entry],
                        gains: vec![],
                    };
                    self.record(info, change, review)?;
                    let adds = take_along(info, version, &mut review.others)?;
                    self.make_way(info, &review.others)?;
                    self.shared_update(info, d, version, rewritten, adds)?;
                }
                ("update", Some(d), false) if d.version.contains(',') => {
                    return Err(format!(
                        "{name} has several installed versions in this workspace ({}), so there is no single one to update. Narrow its requirement in the root Cargo.toml until one remains, then try again.",
                        d.version
                    ));
                }
                _ => return Err("Choose a new declaration or a resolved workspace update.".into()),
            }
            return Ok(());
        }
        if !matches!(destination, "workspace" | "member")
            || r.members.is_empty()
            || r.members.iter().collect::<BTreeSet<_>>().len() != r.members.len()
            || r.members.iter().any(|m| !info.members.contains_key(m))
        {
            return Err("Select valid workspace members".into());
        }
        if action == "add" {
            own_source(info, &r.members, name, &r.kind)?;
        }
        let refs: Vec<_> = info.deps.iter().filter(|d| d.name == name).collect();
        review.inheritors = refs
            .iter()
            .filter(|d| d.shared)
            .map(|d| d.member.clone())
            .collect();
        let shared = destination == "workspace";
        if shared || (action == "add" && !version.is_empty() && declaration.is_some()) {
            if action != "add"
                || version.is_empty()
                || refs
                    .iter()
                    .any(|d| r.members.contains(&d.member) && d.kind == r.kind)
            {
                return Err("Choose a new dependency to install".into());
            }
            let mut fields = r.fields(shared);
            let mut change = Change::Installs {
                version: version.clone(),
                entries: vec![],
                gains: r.members.clone(),
            };
            review.summary = format!(
                "{} in {}",
                if shared {
                    "Inherit from workspace"
                } else {
                    "Install directly"
                },
                r.members.join(", ")
            );
            if shared {
                if let Some(d) = declaration {
                    if !d.registry || d.name != name {
                        return Err(
                            "Cannot inherit a different source or renamed dependency".into()
                        );
                    }
                    let defaults = r.defaults.unwrap_or(true);
                    if !defaults && d.defaults {
                        return Err("Default features are enabled by the workspace".into());
                    }
                    if defaults && !d.defaults {
                        fields.insert("default-features", true.into());
                    }
                    review
                        .summary
                        .push_str(&format!(". Using existing workspace requirement {}", d.req));
                    // The declaration decides the version, not the request.
                    review.title = format!("{verb} {name}");
                    change = if semver::Version::parse(&d.version).is_ok() {
                        Change::Expects {
                            version: d.version.clone(),
                            declaration: Entry::workspace(d),
                            gains: r.members.clone(),
                        }
                    } else {
                        Change::CargoPicks
                    };
                } else {
                    let mut root = r.fields(false);
                    root.remove("features");
                    self.add_root(info, name, root)?;
                }
            }
            for member in &r.members {
                self.edit(info, &info.members[member], |doc| {
                    insert(doc.as_item_mut(), section, name, fields.clone())?;
                    Ok(true)
                })?;
            }
            self.record(info, change, review)?;
            return self.make_way(info, &review.others);
        }
        if action == "remove" {
            return self.remove_members(info, r, &refs, review);
        }
        self.member_change(info, r, &refs, review)
    }
    fn remove_members(
        &mut self,
        info: &Workspace,
        r: &Request,
        refs: &[&Dependency],
        review: &mut Review,
    ) -> Outcome<()> {
        let name = &r.name;
        for member in &r.members {
            let mut matches = refs
                .iter()
                .filter(|d| d.member == *member && d.kind == r.kind);
            let existing = matches.next();
            if matches.next().is_some() || existing.is_some_and(|d| d.target.is_some()) {
                return Err(TARGET.into());
            }
            let dep = existing.ok_or("Dependency not declared for this member and kind")?;
            let mut cmd = words(&["remove", identifier(&dep.key)?]);
            if r.kind != "normal" {
                cmd.push(format!("--{}", r.kind));
            }
            cmd.extend(words(&["-p", member]));
            let place = self.commands.len();
            let path = &info.members[member];
            // Cargo also drops a root declaration that no member inherits any more.
            self.writes.insert(place, vec![path.clone(), ROOT.into()]);
            let gone = Asked {
                path: path.clone(),
                slot: own_slot(&dep.kind, &dep.key)?,
                spec: None,
                holds: false,
            };
            self.asked.insert(place, gone);
            self.commands.push(cmd);
        }
        review.title = format!("Remove {name}?");
        review.confirmation = Some("Remove dependency");
        review.summary = format!("Remove {name} from {}.", r.members.join(", "));
        Ok(())
    }
    fn skips_review(&self) -> bool {
        self.quick && matches!(Cooldown::read(), Ok(None))
    }
    /// Judges a change by what its builder recorded, what that means for the
    /// entries nobody selected and the lockfile, never by the request. It is
    /// quick only when every other entry is sure to move with it or is not
    /// touched, and every selected entry uses a crates.io version that the new
    /// one can replace on its compatibility line. A new install also moves no
    /// other member, a pin that several members share is not replaced, a
    /// requirement that members inherit admits one line, no fork can make Cargo
    /// refuse, and no patch can replace the crate.
    fn judge(&mut self, info: &Workspace, others: &Others) -> Outcome<()> {
        let Some(change) = &self.change else {
            return Ok(());
        };
        let (entries, gains) = (change.entries(), change.gains());
        let complete = change.is_complete(self);
        let Some(version) = change.version() else {
            self.quick = complete && entries.iter().all(|e| plain(&e.requirement));
            return Ok(());
        };
        let (Ok(new), Some(lock)) = (semver::Version::parse(version), info.lockfile()?) else {
            return Ok(());
        };
        let not_newer = |v: &semver::Version| v.cmp_precedence(&new) != Ordering::Greater;
        let mut held = locked(lock, &self.name);
        held.retain(|v| same_line(v, &new));
        let patch = match change {
            Change::Installs { .. } | Change::Expects { .. } => {
                let patches = patched(info, &self.name)?;
                patches.named || !patches.unused.is_empty()
            }
            // Cargo resolves no new version for these.
            Change::Declares { .. } | Change::Stays { .. } | Change::CargoPicks => false,
        };
        // Nothing checks afterwards which version an inheriting member got.
        let open = matches!(change, Change::Expects { declaration, .. }
            if !on_one_line(&declaration.requirement, &new));
        self.quick = complete
            && !patch
            && !open
            && self.held_up.as_ref().is_none_or(|h| h.stays.is_none())
            && !others.iter().any(|(_, fate)| fate.needs_review())
            && new.pre.is_empty()
            && entries.iter().all(|e| {
                !e.shared_pin()
                    && plain(&e.requirement)
                    && semver::Version::parse(&e.installed)
                        .is_ok_and(|v| held.contains(&v) && not_newer(&v))
            })
            && held.iter().all(not_newer)
            && (gains.is_empty()
                || held
                    .iter()
                    .all(|v| v.cmp_precedence(&new) == Ordering::Equal));
        Ok(())
    }
    /// Says in the summary what the change means for the entries nobody selected,
    /// and keeps their versions for the footer.
    fn describe(&mut self, info: &Workspace, review: &mut Review) -> Outcome<()> {
        let Some(change) = &self.change else {
            return Ok(());
        };
        let name = &self.name;
        let what = if review.installs { "install" } else { "update" };
        let selected: BTreeSet<_> = info
            .deps
            .iter()
            .filter(|d| d.name == *name && change.selects(d))
            .map(|d| &d.member)
            .chain(change.gains())
            .collect();
        // The change is about this member already, in another section.
        let label = |d: &Dependency| -> Outcome<String> {
            Ok(if selected.contains(&d.member) && !change.selects(d) {
                format!("{} ({})", d.member, section(&d.kind)?)
            } else {
                d.member.clone()
            })
        };
        let (mut updates, mut blocks, mut unclear) = (vec![], vec![], vec![]);
        let (mut moves, mut may_move) = (BTreeSet::new(), BTreeSet::new());
        for (d, fate) in &review.others {
            let (member, req, section) = (&d.member, &d.req, section(&d.kind)?);
            let entry = format!("{name} in {member} ({section})");
            match fate {
                Fate::Moves => {
                    moves.insert(label(d)?);
                }
                Fate::MayMove => {
                    may_move.insert(label(d)?);
                }
                Fate::Updates(new) => {
                    updates.push(format!("Also updates {entry} from {req} to {new}."));
                }
                Fate::Blocks { .. } => {
                    let file = if d.shared {
                        "the root Cargo.toml"
                    } else {
                        &info.members[member]
                    };
                    blocks.push(format!(
                        "{entry} requires {req} and stays as it is. If Cargo refuses this {what}, change it in {file}."
                    ));
                }
                Fate::Unclear => unclear.push(format!(
                    "{entry} requires {req}, but its installed version is not known. Cargo may change it too."
                )),
            }
        }
        let new = change.target();
        let moved = |members: &BTreeSet<String>| {
            let members: Vec<_> = members.iter().map(String::as_str).collect();
            let new = new.as_ref().filter(|_| !members.is_empty())?;
            Some(format!(
                "Also moves {name} to {new} in {}.",
                members.join(", ")
            ))
        };
        let mut rest = vec![];
        if !may_move.is_empty() {
            let members: Vec<_> = may_move.into_iter().collect();
            rest.push(format!(
                "Cargo may also move {name} in {}.",
                members.join(", ")
            ));
        }
        if let (Change::Installs { .. }, Some(new), Some(lock)) = (change, &new, info.lockfile()?) {
            let left = change.versions_left();
            let mut old = locked(lock, name);
            old.retain(|v| {
                left.contains(v) || same_line(v, new) && v.cmp_precedence(new) != Ordering::Equal
            });
            let mut used = false;
            for v in &old {
                used |= info.dependencies_use(name, v)?;
            }
            if used {
                rest.push(format!(
                    "Dependencies of dependencies move to {name} {new} too."
                ));
                self.watched.said = true;
            }
        }
        // There is no version to compare the entries with, so none is named.
        if matches!(change, Change::CargoPicks)
            && info.deps.iter().any(|d| d.name == *name && d.registry)
        {
            rest.push(format!(
                "Cargo picks the version and may move other entries of {name}."
            ));
        }
        let held = self.held_up.as_ref();
        let refusal = held.and_then(|h| Some((h.stays.as_ref()?, &h.from)));
        let refusal = refusal.map(|(who, old)| {
            format!("Another source also has a version of {name} that fits. Cargo may refuse this {what} while {who} on {old}.")
        });
        let texts: Vec<_> = [updates, blocks, unclear]
            .into_iter()
            .flatten()
            .chain(moved(&moves))
            .chain(rest)
            .chain(refusal)
            .collect();
        if !texts.is_empty() {
            let space = if review.summary.is_empty() { "" } else { ". " };
            review.summary =
                review.summary.trim_end_matches('.').to_owned() + space + &texts.join(" ");
        }
        // The page names the entries it changes, but not who inherits a declaration.
        let workspace = change.entries().iter().any(|e| e.member.is_none());
        for d in &info.deps {
            if d.name == *name && d.registry && (workspace || !change.selects(d)) {
                let before = WatchedEntry {
                    label: label(d)?,
                    requirement: d.req.clone(),
                    versions: d.version.clone(),
                };
                self.watched.entries.insert(place(d), before);
            }
        }
        self.watched.deeper = info.dependencies_versions(name);
        Ok(())
    }
    /// Queues the command that moves the crates.io package before anything else,
    /// when a fork makes that necessary. The builder calls it before it queues a
    /// command, once `take_along` has decided.
    fn make_way(&mut self, info: &Workspace, others: &Others) -> Outcome<()> {
        let Some(change) = &self.change else {
            return Ok(());
        };
        self.held_up = first_step(info, &self.name, change, others)?;
        if let (Some(held), Some(version)) = (&self.held_up, change.version())
            && held.moves
        {
            let spec = package_spec(info.lockfile()?, &self.name, &held.from.to_string());
            self.commands.push(precise(&spec, version));
        }
        Ok(())
    }
    /// Moves the workspace's version: writes the shared requirement when it has to
    /// change, and the members' own ones that block it.
    fn shared_update(
        &mut self,
        info: &Workspace,
        d: &Declaration,
        version: &str,
        rewritten: Option<String>,
        adds: Vec<Add>,
    ) -> Outcome<()> {
        if rewritten.is_none() && adds.is_empty() {
            let spec = package_spec(info.lockfile()?, &d.name, &d.version);
            self.commands.push(precise(&spec, version));
            return Ok(());
        }
        if let Some(requirement) = rewritten {
            self.edit(info, ROOT, |doc| set_requirement(doc, &d.key, &requirement))?;
        }
        self.add_all(adds);
        self.requirements = true;
        Ok(())
    }
    /// Changes the chosen entries together, whatever their order. `cargo add`
    /// gives an own entry its requirement and choices. An inherited one keeps
    /// `workspace = true`: the member gets its choices, the lockfile its version.
    fn member_change<'a>(
        &mut self,
        info: &'a Workspace,
        r: &Request,
        refs: &[&Dependency],
        review: &mut Review<'a>,
    ) -> Outcome<()> {
        let version = r.version.as_str();
        let installs = r.action == "add";
        if version.is_empty() && !installs {
            return Err("Choose a registry version".into());
        }
        let chosen = |d: &&&Dependency| r.members.contains(&d.member) && d.kind == r.kind;
        for dep in refs.iter().filter(chosen).filter(|d| d.shared) {
            if !version.is_empty() && (installs || new_requirement(&dep.req, version)?.is_some()) {
                return Err(mixed(refs, r).unwrap_or_else(|| SHARED_REQUIREMENT.into()));
            }
        }
        let mut adds = vec![];
        let mut installed = BTreeSet::new();
        let mut entries = vec![];
        let mut gains = vec![];
        for member in &r.members {
            let mut known = false;
            for dep in refs.iter().filter(chosen).filter(|d| d.member == *member) {
                known = true;
                if !dep.registry {
                    return Err(REPLACE.into());
                }
                let mut entry = Entry::own(dep);
                if dep.shared {
                    self.choose_features(info, r, dep)?;
                } else if dep.target.is_none() && dep.key == dep.name {
                    adds.push(Add::choices(info, r, member, Some(dep))?);
                    entry.rewritten = (!version.is_empty()).then(|| r.requirement(Some(dep)));
                    entries.push(entry);
                    continue;
                } else if version.is_empty()
                    || !r.features.is_empty()
                    || r.new_defaults(dep).is_some()
                    || new_requirement(&dep.req, version)?.is_some()
                {
                    let edit = dep.target.is_some();
                    return Err(if edit { TARGET } else { REPLACE }.into());
                }
                entries.push(entry);
                installed.insert(dep.version.as_str());
            }
            if !known {
                if !installs {
                    return Err("Choose a version of an installed dependency".into());
                }
                // The page showed an entry that is gone. Cargo would add the crate
                // again, from a root declaration of that name or at a version it picks.
                if version.is_empty() {
                    return Err(format!(
                        "{member} no longer has {} in [{}]. Refresh and try again.",
                        r.name,
                        section(&r.kind)?
                    ));
                }
                gains.push(member.clone());
                adds.push(Add::choices(info, r, member, None)?);
            }
        }
        let change = if !version.is_empty() {
            Change::Installs {
                version: version.into(),
                entries,
                gains,
            }
        } else {
            Change::Stays { entries }
        };
        self.record(info, change, review)?;
        if version.is_empty() || installs {
            self.make_way(info, &review.others)?;
            self.add_all(adds);
            return Ok(());
        }
        adds.extend(take_along(info, version, &mut review.others)?);
        self.make_way(info, &review.others)?;
        if !adds.is_empty() {
            self.add_all(adds);
            self.requirements = true;
            return Ok(());
        }
        let lock = info.lockfile()?;
        for from in installed {
            let spec = if from.is_empty() || from.contains(',') {
                r.name.clone()
            } else {
                package_spec(lock, &r.name, from)
            };
            self.commands.push(precise(&spec, version));
        }
        Ok(())
    }
    /// Writes the requested features an inherited entry does not have yet, and
    /// `default-features` when it changes, to the member's manifest.
    fn choose_features(&mut self, info: &Workspace, r: &Request, d: &Dependency) -> Outcome<()> {
        let defaults = r.new_defaults(d);
        if defaults == Some(false) {
            return Err(format!(
                "{} inherits {}, so its default features cannot be turned off there. Change the workspace declaration, or select only members with their own version.",
                d.member, d.name
            ));
        }
        let missing: Vec<_> = r
            .features
            .iter()
            .filter(|f| !d.features.contains(f))
            .collect();
        if missing.is_empty() && defaults.is_none() {
            return Ok(());
        }
        if d.target.is_some() {
            return Err(TARGET.into());
        }
        let section = section(&d.kind)?;
        self.edit(info, &info.members[&d.member], |doc| {
            let old = section.replace('-', "_");
            let section = if doc.contains_key(section) {
                section
            } else {
                &old
            };
            let entry = doc
                .get_mut(section)
                .and_then(|s| s.get_mut(&d.key))
                .and_then(Item::as_table_like_mut)
                .ok_or("Missing inherited dependency")?;
            if defaults.is_some() {
                entry.insert("default-features", toml_edit::value(true));
            }
            if !missing.is_empty() {
                let names = entry
                    .entry("features")
                    .or_insert(toml_edit::value(toml_edit::Array::new()))
                    .as_array_mut()
                    .ok_or("Invalid features")?;
                names.extend(missing.into_iter().map(String::as_str));
            }
            Ok(true)
        })
    }
    /// Queues the commands. One that may write nothing runs first, while the old
    /// requirements still resolve: after another it could fail and prove nothing.
    fn add_all(&mut self, mut adds: Vec<Add>) {
        adds.sort_by_key(|add| !add.asked.holds);
        for add in adds {
            let place = self.commands.len();
            self.writes.insert(place, vec![add.asked.path.clone()]);
            self.asked.insert(place, add.asked);
            self.commands.push(add.cmd);
        }
    }
    fn add_root(&mut self, info: &Workspace, name: &str, fields: InlineTable) -> Outcome<()> {
        self.edit(info, ROOT, |doc| {
            insert(
                doc.get_mut("workspace")
                    .ok_or("No explicit Cargo workspace")?,
                "dependencies",
                name,
                fields,
            )?;
            Ok(true)
        })
    }

    pub fn apply(
        self,
        project: &host::Project,
        token: &Value,
        confirmed: Option<&str>,
        task: &host::Task,
    ) -> Outcome<Value> {
        if self.batch && Cooldown::read()?.is_some() {
            return Err("Update all is disabled during a release cooldown.".into());
        }
        if token != &self.token || project.root().map_err(explain)? != self.root {
            return Err(EXPIRED.into());
        }
        if !self.skips_review() && confirmed != Some(self.token.as_str()) {
            return Err("Confirm this change in the review first.".into());
        }
        for (path, text) in &self.before {
            check_saved(project, path, text)?;
        }
        if self.snapshot(project)? != self.before {
            return Err("Files changed since preview. Refresh and preview again.".into());
        }
        let mut written = BTreeSet::new();
        let mut output = String::new();
        // What Cargo may have written: the lockfile once a command has started,
        // also one of the check at the end, and a manifest once a command that
        // names it has.
        let mut cargos = BTreeSet::new();
        let mut started = 0;
        let result: Outcome<Files> = (|| {
            for (path, content) in &self.edits {
                replace(project, path, &self.before[path], content)?;
                written.insert(path);
            }
            for (place, cmd) in self.commands.iter().enumerate() {
                started = place + 1;
                cargos.insert(LOCK);
                cargos.extend(
                    self.writes
                        .get(&place)
                        .into_iter()
                        .flatten()
                        .map(String::as_str),
                );
                match run(project, cmd, task) {
                    Ok(text) => output.push_str(&text),
                    // It wrote its requirement; the ones still to come may block it.
                    Err(Failure::Code(_)) if self.wrote_unfinished(project, place) => {}
                    Err(failure) => return Err(failure.into()),
                }
            }
            self.settle(project, task, &mut cargos, &mut output)?;
            let mut after = self.snapshot(project)?;
            self.check(&after)?;
            // An edit made meanwhile is no part of what the change did.
            for (path, text) in &mut after {
                if let Some(before) = self.before.get(path)
                    && text != before
                    && !self.altered(path, text, self.commands.len())
                {
                    text.clone_from(before);
                }
            }
            Ok(after)
        })();
        let (after, error) = match result {
            Ok(after) => (Ok(after), None),
            Err(mut reason) => {
                for problem in self.restore(project, &written, &cargos, started, task) {
                    reason.push('\n');
                    reason.push_str(&problem);
                }
                (self.snapshot(project), Some(reason))
            }
        };
        let unchanged = after.as_ref() == Ok(&self.before);
        // Why Undo is not offered, empty when it is.
        let undo = match &after {
            // The change before this one is still the last that altered a file.
            Ok(_) if error.is_none() && unchanged => String::new(),
            Ok(after) if error.is_none() => self.keep(after),
            _ => "Undo is not offered: the change failed.".into(),
        };
        let mut changes = match after {
            Ok(after) => diff(&self.before, &after),
            Err(e) => format!("Cannot show what changed. {e}"),
        };
        if unchanged && error.is_some() {
            changes = "Every file is as it was before the change.".into();
        } else if changes.is_empty() {
            changes = if output.is_empty() {
                "No changes.".into()
            } else {
                output
            };
        }
        // After `keep`: Undo is there, however long Cargo takes for this.
        let moves = if error.is_none() && !unchanged {
            self.moved_entries(project)
        } else {
            String::new()
        };
        let changes: String = changes.chars().take(60000).collect();
        Ok(json!({"diff":changes,"error":error,"moves":moves,"undo":undo,"unchanged":unchanged}))
    }
    /// Says which of the watched entries got another version. A workspace that
    /// cannot be read any more is no error, since the change is done.
    ///
    /// Two entries of one crate in one section share a list when the graph is
    /// known, so a swap between them is not seen. Without the graph an equal list
    /// does not prove that the entry stayed, and nothing is said. A change of
    /// source at the same version is not named. With two patches of one crate the
    /// review can miss a member. An entry that a patch supplies, and that is off or
    /// has no graph, can still be named with another entry's version when its
    /// requirement admits that one.
    fn moved_entries(&self, project: &host::Project) -> String {
        match &self.change {
            Some(
                Change::Installs { .. }
                | Change::Expects { .. }
                | Change::Stays { .. }
                | Change::CargoPicks,
            ) => {}
            // Nobody uses a new declaration yet.
            Some(Change::Declares { .. }) | None => return String::new(),
        }
        let (name, watched) = (&self.name, &self.watched);
        let deeper = watched.deeper.as_ref();
        let nobody = deeper.is_none_or(BTreeSet::is_empty) && !watched.said;
        if watched.entries.is_empty() && nobody {
            return String::new();
        }
        let Ok(info) = Workspace::load(project) else {
            return format!("Cargo may have moved {name} in other members.");
        };
        let now: BTreeMap<_, _> = info.deps.iter().map(|d| (place(d), d)).collect();
        let mut moved: BTreeMap<semver::Version, BTreeSet<&str>> = BTreeMap::new();
        let mut may_move = BTreeSet::new();
        for (place, before) in &watched.entries {
            let after = now.get(place);
            let versions = after.map_or("", |d| d.version.as_str());
            if versions == before.versions && !versions.is_empty() {
                continue;
            }
            // The lists can hold versions of the member's other entries, so each
            // side needs one that this entry admits.
            let known = !admitted(&before.requirement, &before.versions).is_empty()
                && before.versions.split(", ").all(|v| v != versions);
            // Several versions do not parse as one.
            match (after, semver::Version::parse(versions)) {
                (Some(d), Ok(new)) if known && admits(&d.req, &new) => {
                    moved.entry(new).or_default().insert(&before.label);
                }
                _ => {
                    may_move.insert(before.label.as_str());
                }
            }
        }
        let names = |labels: BTreeSet<&str>| labels.into_iter().collect::<Vec<_>>().join(", ");
        let mut texts: Vec<_> = moved
            .into_iter()
            .map(|(new, labels)| format!("Also moved {name} to {new} in {}.", names(labels)))
            .collect();
        if !may_move.is_empty() {
            texts.push(format!(
                "Cargo may have moved {name} in {}.",
                names(may_move)
            ));
        }
        match (deeper, info.dependencies_versions(name)) {
            (Some(before), Some(after)) if *before != after => texts.push(format!(
                "Dependencies of dependencies moved to another version of {name} too."
            )),
            (Some(_), Some(_)) => {}
            _ if watched.said => texts.push(format!(
                "Dependencies of dependencies may have moved to another version of {name} too."
            )),
            _ => {}
        }
        texts.join(" ")
    }
    /// Whether the entry has the version, of those `found` for it. The lockfile
    /// lists a member's versions, not which entry uses which.
    fn has_version(&self, entry: &Use, found: &[semver::Version], new: &semver::Version) -> bool {
        let another = |u: &Use| {
            !std::ptr::eq(u, entry) && u.member == entry.member && admits(&u.requirement, new)
        };
        found.contains(new) && (found.len() == 1 || !self.uses.iter().any(another))
    }
    /// The entries that were promised the chosen version, with the change and that
    /// version. `None` when there are none.
    fn promised(&self) -> Option<(&Change, semver::Version, Vec<&Use>)> {
        let change = self.change.as_ref()?;
        let promised: Vec<_> = self.uses.iter().filter(|u| u.promised).collect();
        (!promised.is_empty()).then_some((change, change.target()?, promised))
    }
    /// Moves the entries that were promised the chosen version to it. Cargo may have
    /// locked another one that the requirement admits: that one is moved once, when
    /// it is a version the review was about. `check` judges what is left.
    /// Adds the lockfile to `cargos` when it runs a command.
    fn settle(
        &self,
        project: &host::Project,
        task: &host::Task,
        cargos: &mut BTreeSet<&str>,
        output: &mut String,
    ) -> Outcome<()> {
        let Some((change, new, promised)) = self.promised() else {
            return Ok(());
        };
        let name = &self.name;
        let left = change.versions_left();
        let mut moved = BTreeSet::new();
        // Only a command that runs here changes it in the meantime.
        let read = || {
            let lock = parse(&disk_text(project, LOCK)?)?;
            Ok::<_, String>((locked_versions(&lock)?, lock))
        };
        let (mut versions, mut lock) = read()?;
        for entry in promised {
            loop {
                let found = entry.found(name, &versions);
                if self.has_version(entry, &found, &new) {
                    break;
                }
                let crates_io = locked(&lock, name);
                let from = found.iter().find(|v| {
                    **v != new
                        && (same_line(v, &new) || left.contains(v))
                        && crates_io.contains(v)
                        && !moved.contains(*v)
                });
                let Some(from) = from else {
                    return Ok(());
                };
                let spec = package_spec(Some(&lock), name, &from.to_string());
                let cmd = precise(&spec, &new.to_string());
                cargos.insert(LOCK);
                output.push_str(&run(project, &cmd, task)?);
                moved.insert(from.clone());
                (versions, lock) = read()?;
            }
        }
        Ok(())
    }
    /// Makes sure that the change is in the files the reply is about: what the
    /// plugin wrote, what each command was asked for, and the chosen version for
    /// every entry that was promised it. Commands that ended well prove none of it,
    /// since another program can save an older text over theirs. A save after these
    /// files were read is not seen.
    fn check(&self, after: &Files) -> Outcome<()> {
        let changed = |path: &str| format!("{path} {CHANGED}");
        let read = |path: &str| {
            let text = after.get(path).ok_or_else(|| changed(path))?;
            specs(text).map_err(|_| changed(path))
        };
        for (path, text) in &self.edits {
            let (old, new, now) = (specs(&self.before[path])?, specs(text)?, read(path)?);
            let slots: BTreeSet<_> = old.keys().chain(new.keys()).collect();
            let mut written = slots.into_iter().filter(|s| old.get(s) != new.get(s));
            if !written.all(|slot| is_as_asked(&now, slot, new.get(slot))) {
                return Err(changed(path));
            }
        }
        for asked in self.asked.values() {
            if !is_as_asked(&read(&asked.path)?, &asked.slot, asked.spec.as_ref()) {
                return Err(changed(&asked.path));
            }
        }
        let Some((_, new, promised)) = self.promised() else {
            return Ok(());
        };
        let name = &self.name;
        let lock = parse(after.get(LOCK).ok_or_else(|| changed(LOCK))?)?;
        let versions = locked_versions(&lock)?;
        for entry in promised {
            let found = entry.found(name, &versions);
            if self.has_version(entry, &found, &new) {
                continue;
            }
            return Err(
                if !locked_anywhere(&lock, name)
                    .iter()
                    .any(|v| same_line(v, &new))
                {
                    format!("Cargo locked no {name} version compatible with {new}.")
                } else if let [kept] = found.as_slice() {
                    format!("Cargo kept {name} {kept} for {}, not {new}.", entry.member)
                } else {
                    format!(
                        "Cargo.lock does not show which {name} version {} uses.",
                        entry.member
                    )
                },
            );
        }
        Ok(())
    }
    /// Whether a `cargo add` that failed did its work: its entry is as asked, and a
    /// later one still has to change its own requirement of the same crate. A
    /// changed file is no proof, since a hand edit changes it too, and neither is a
    /// requirement that was there already.
    fn wrote_unfinished(&self, project: &host::Project, place: usize) -> bool {
        let is_add = |cmd: &Vec<String>| cmd[0] == "add";
        if !self.requirements || !self.commands[place + 1..].iter().any(is_add) {
            return false;
        }
        let asked = self.asked.get(&place).filter(|asked| !asked.holds);
        asked.is_some_and(|asked| {
            let specs = disk_text(project, &asked.path).and_then(|text| specs(&text));
            specs.is_ok_and(|specs| is_as_asked(&specs, &asked.slot, asked.spec.as_ref()))
        })
    }
    /// Whether the change altered this file, whose text is now `after` and differs.
    /// Otherwise someone edited it meanwhile. Only the first `started` commands count.
    fn altered(&self, path: &str, after: &str, started: usize) -> bool {
        if path == LOCK || self.edits.contains_key(path) {
            return true;
        }
        if !self.writes.values().flatten().any(|named| named == path) {
            return false;
        }
        let asked = self.asked.range(..started);
        let entries: Vec<_> = asked
            .filter(|(_, asked)| asked.path == path)
            .map(|(_, Asked { slot, .. })| [slot.1.as_str(), slot.2.as_str()])
            .collect();
        altered_by_cargo(&self.before[path], after, &entries)
    }
    /// Keeps what this apply changed, for one Undo.
    fn keep(&self, after: &Files) -> String {
        let created = !self.before.contains_key(LOCK) && after.contains_key(LOCK);
        let saved = if created {
            Err("this change created Cargo.lock.".into())
        } else {
            let files = after
                .iter()
                .filter_map(|(path, after)| {
                    let before = self.before.get(path)?;
                    // The lockfile is kept even when unchanged: Undo refuses once it moves.
                    (path == LOCK || before != after)
                        .then(|| (path.clone(), (before.clone(), after.clone())))
                })
                .collect();
            store::save(&self.root, files)
        };
        match saved {
            Ok(()) => String::new(),
            Err(reason) => {
                // The change before this one is no longer the last.
                store::clear(&self.root);
                format!("Undo is not offered: {reason}")
            }
        }
    }
    /// Puts back what a failed apply changed, file by file, and returns what the
    /// user has to know: each file it could not restore, and a new lockfile.
    fn restore(
        &self,
        project: &host::Project,
        written: &BTreeSet<&String>,
        cargos: &BTreeSet<&str>,
        started: usize,
        task: &host::Task,
    ) -> Vec<String> {
        task.report(0, None, Some("Restoring files"));
        let after: Vec<_> = self
            .before
            .iter()
            .filter(|(path, _)| {
                path.as_str() == LOCK
                    || written.contains(path)
                    || self.writes.values().flatten().any(|named| named == *path)
            })
            .map(|(path, before)| (path, before, disk_text(project, path)))
            .collect();
        let mut problems = vec![];
        for (path, before, current) in after {
            if current.as_ref() == Ok(before) {
                continue;
            }
            task.report(0, None, Some(&format!("Restoring {path}")));
            // Cargo's writes are known only from the file. A manifest goes back whole once a
            // command that asked for an entry there has started. The root of a removal, which
            // Cargo may only have cleaned up, goes back when Cargo altered it. Any other file
            // must still hold our own text, or it was edited by hand.
            let restored = current.and_then(|current| {
                let ours = self.edits.get(path).unwrap_or(before);
                let mut asked = self.asked.range(..started);
                let asked = asked.any(|(_, asked)| asked.path == *path);
                let cargos = cargos.contains(path.as_str())
                    && (asked || self.altered(path, &current, started));
                let expected = if cargos { &current } else { ours };
                replace(project, path, expected, before)
            });
            if let Err(e) = restored {
                problems.push(format!("Could not restore {path}. {}", about(path, &e)));
            }
        }
        if !self.before.contains_key(LOCK) && project.exists(LOCK).unwrap_or(false) {
            problems.push("Cargo.lock was created and stays.".into());
        }
        problems
    }
    fn snapshot(&self, project: &host::Project) -> Outcome<Files> {
        let mut files = Files::new();
        for path in self.before.keys().filter(|p| p.as_str() != LOCK) {
            files.insert(path.clone(), disk_text(project, path)?);
        }
        if project.exists(LOCK).map_err(explain)? {
            files.insert(LOCK.into(), disk_text(project, LOCK)?);
        }
        Ok(files)
    }
}

/// Whether Cargo altered a manifest whose text differs after its commands for these
/// entries, each a section and a key. Cargo writes the whole file again, also when it
/// has nothing to change there. An edit by hand that takes out a key or a header, or
/// changes one of the entries or `[features]`, counts as Cargo's.
#[doc(hidden)]
pub fn altered_by_cargo(before: &str, after: &str, entries: &[[&str; 2]]) -> bool {
    // Cargo only writes text that parses.
    let (Ok(old), Ok(new)) = (parse(before), parse(after)) else {
        return false;
    };
    let features = |doc: &DocumentMut| doc.get("features").map(Item::to_string);
    let entry = |doc: &DocumentMut, [section, key]: [&str; 2]| {
        Some(doc.get(section)?.get(key)?.to_string())
    };
    // The first is a file in which Cargo changed only the layout, as its line ends.
    old.to_string() == after
        || loses(old.as_table(), new.as_table())
        || features(&old) != features(&new)
        || entries.iter().any(|&e| entry(&old, e) != entry(&new, e))
}
/// Whether a key or a header of `old` is gone in `new`, at any depth.
fn loses(old: &dyn TableLike, new: &dyn TableLike) -> bool {
    old.iter().any(|(key, was)| {
        let Some(now) = new.get(key) else {
            return true;
        };
        let implicit = |item: &Item| item.as_table().map(Table::is_implicit);
        implicit(was) == Some(false) && implicit(now) == Some(true)
            || was
                .as_table_like()
                .is_some_and(|was| now.as_table_like().is_none_or(|now| loses(was, now)))
    })
}

/// One `=`, `^` or `~` requirement. Lists, wildcards and ranges open the review.
fn plain(requirement: &str) -> bool {
    use semver::Op::{Caret, Exact, Tilde};
    semver::VersionReq::parse(requirement).is_ok_and(
        |r| matches!(r.comparators.as_slice(), [c] if matches!(c.op, Exact | Caret | Tilde)),
    )
}

/// `None` when `requirement` already admits `version`, else the one to write.
fn new_requirement(requirement: &str, version: &str) -> Outcome<Option<String>> {
    let accepted = semver::VersionReq::parse(requirement)
        .map_err(|_| format!("Cannot read the requirement {requirement}."))?;
    let parsed = semver::Version::parse(version).map_err(|_| "Invalid version")?;
    Ok((!accepted.matches(&parsed)).then(|| format!("{}{version}", operator(requirement))))
}

fn same_requirement(a: &str, b: &str) -> bool {
    let parse = semver::VersionReq::parse;
    matches!((parse(a), parse(b)), (Ok(a), Ok(b)) if a == b)
}

/// The names a manifest can give its sections of dependencies.
const SECTIONS: [&str; 5] = [
    "dependencies",
    "dev-dependencies",
    "build-dependencies",
    "dev_dependencies",
    "build_dependencies",
];

/// The place of a member's own entry, outside `[target]`.
fn own_slot(kind: &str, key: &str) -> Outcome<Slot> {
    Ok((String::new(), section(kind)?.into(), key.into()))
}

/// Every dependency entry of a manifest: its own, those `[workspace]` declares and
/// those of each `[target]`.
fn specs(manifest: &str) -> Outcome<BTreeMap<Slot, Spec>> {
    let doc = parse(manifest)?;
    let mut tables = vec![(String::new(), doc.as_item())];
    tables.extend(doc.get("workspace").map(|t| ("workspace".into(), t)));
    let targets = doc.get("target").and_then(Item::as_table_like);
    for (target, table) in targets.into_iter().flat_map(|t| t.iter()) {
        tables.push((format!("target.{target}"), table));
    }
    let mut specs = BTreeMap::new();
    for (name, table) in tables {
        for section in SECTIONS {
            let entries = table.get(section).and_then(Item::as_table_like);
            for (key, entry) in entries.into_iter().flat_map(|t| t.iter()) {
                let slot = (name.clone(), section.into(), key.into());
                specs.insert(slot, Spec::read(entry));
            }
        }
    }
    Ok(specs)
}

/// Whether the entry in this place is as asked, or gone when `asked` is `None`.
fn is_as_asked(specs: &BTreeMap<Slot, Spec>, slot: &Slot, asked: Option<&Spec>) -> bool {
    match (asked, specs.get(slot)) {
        (Some(asked), Some(entry)) => asked.is_met_by(entry),
        (None, None) => true,
        _ => false,
    }
}

/// The pin a rewritten requirement keeps: `=` or `~`, and nothing for the rest.
fn operator(requirement: &str) -> &'static str {
    match requirement.trim_start().chars().next() {
        Some('=') => "=",
        Some('~') => "~",
        _ => "",
    }
}

/// What to tell the user when the chosen members have their own entries and
/// inherited ones: that asks for two different changes.
fn mixed(refs: &[&Dependency], r: &Request) -> Option<String> {
    let members = |shared: bool| {
        let names: BTreeSet<_> = refs
            .iter()
            .filter(|d| d.shared == shared && d.kind == r.kind && r.members.contains(&d.member))
            .map(|d| d.member.as_str())
            .collect();
        names.into_iter().collect::<Vec<_>>().join(", ")
    };
    let (own, inherited) = (members(false), members(true));
    (!own.is_empty() && !inherited.is_empty()).then(|| {
        format!(
            "These members have their own version of {}: {own}. These inherit it from the workspace: {inherited}. Select only one of the two groups.",
            r.name
        )
    })
}

fn set_requirement(doc: &mut DocumentMut, key: &str, requirement: &str) -> Outcome<bool> {
    let entry = doc
        .get_mut("workspace")
        .and_then(|w| w.get_mut("dependencies"))
        .and_then(|d| d.get_mut(key))
        .ok_or("Missing workspace declaration")?;
    let slot = if entry.is_str() {
        Some(entry)
    } else {
        entry.get_mut("version")
    };
    let value = slot
        .and_then(Item::as_value_mut)
        .ok_or("Missing workspace requirement")?;
    let decor = value.decor().clone();
    *value = requirement.into();
    *value.decor_mut() = decor;
    Ok(true)
}

/// Names a package of Cargo.lock for `cargo update -p`. Its name and version are
/// enough, unless a fork has the version too: then a crates.io package is named
/// with its source, a form that older Cargo versions may not read. One that a
/// patch supplies has no such name and gets its version only. Cargo refuses that
/// when the patch and a member's own source are at the same version.
fn package_spec(lock: Option<&DocumentMut>, name: &str, version: &str) -> String {
    let parsed = semver::Version::parse(version).ok();
    let ambiguous = lock.zip(parsed).is_some_and(|(lock, version)| {
        let same = |listed: Vec<semver::Version>| {
            let same = listed.iter().filter(|v| v.cmp_precedence(&version).is_eq());
            same.count()
        };
        let crates_io = same(locked(lock, name));
        crates_io > 0 && same(locked_anywhere(lock, name)) > crates_io
    });
    if ambiguous {
        format!("{REGISTRY}#{name}@{version}")
    } else {
        format!("{name}@{version}")
    }
}

fn precise(spec: &str, version: &str) -> Vec<String> {
    words(&["update", "-p", spec, "--precise", version])
}

fn run(project: &host::Project, cmd: &[String], task: &host::Task) -> Result<String, Failure> {
    task.report(0, None, Some(&format!("cargo {}", cmd.join(" "))));
    Ok(cargo(project, cmd)?.stderr)
}

/// Whether Undo can be offered: every file still is as the last change left it.
pub fn can_undo(info: &Workspace) -> bool {
    store::load(&info.root).is_some_and(|record| {
        let mut files = record.files.iter();
        files.all(|(path, (_, after))| info.files.get(path) == Some(after))
    })
}

/// Puts back the files of the last applied change: all of them or none.
pub fn undo(project: &host::Project, task: &host::Task) -> Outcome<Value> {
    let root = project.root().map_err(explain)?;
    let record = store::load(&root).ok_or("There is nothing to undo.")?;
    let info = Workspace::load(project)?;
    for (path, (_, after)) in &record.files {
        let Some(text) = info.files.get(path) else {
            return Err(format!(
                "{path} is not part of this workspace, so nothing was undone."
            ));
        };
        if text != after || check_saved(project, path, after).is_err() {
            return Err(format!(
                "{path} changed or has unsaved edits, so nothing was undone."
            ));
        }
    }
    let mut written = vec![];
    for (path, (before, after)) in record.files.iter().filter(|(_, (b, a))| b != a) {
        task.report(0, None, Some(&format!("Restoring {path}")));
        if let Err(e) = replace(project, path, after, before) {
            let mut reason = format!("Could not undo {path}. {}", about(path, &e));
            for (path, before, after) in written {
                if let Err(e) = replace(project, path, before, after) {
                    reason.push_str(&format!("\n{path} stays undone. {}", about(path, &e)));
                }
            }
            return Err(reason);
        }
        written.push((path, before, after));
    }
    store::clear(&root);
    let (before, after): (Files, Files) = record
        .files
        .into_iter()
        .map(|(path, (before, after))| ((path.clone(), before), (path, after)))
        .unzip();
    Ok(json!({"diff":diff(&after, &before),"undone":true}))
}

/// Refuses unless `path` holds `text` on disk and no editor has unsaved edits
/// of it. An editor may show other line endings than the file has.
fn check_saved(project: &host::Project, path: &str, text: &str) -> Outcome<()> {
    let shown = project.read_file(path).map_err(explain)?;
    if disk_text(project, path)? != text
        || shown.replace("\r\n", "\n") != text.replace("\r\n", "\n")
    {
        return Err(format!(
            "{path} changed or has unsaved edits. Save and preview again."
        ));
    }
    Ok(())
}

fn replace(project: &host::Project, path: &str, expected: &str, content: &str) -> Outcome<()> {
    if disk_text(project, path)? != expected {
        return Err(format!("{path} {CHANGED}"));
    }
    project.write_file(path, content).map_err(explain)
}

const CHANGED: &str = "changed during apply";

/// A reason that follows a sentence already naming `path`.
fn about(path: &str, reason: &str) -> String {
    match reason.strip_prefix(path) {
        Some(rest) if rest.trim_start() == CHANGED => "It changed during apply.".into(),
        _ => reason.into(),
    }
}

impl Request {
    /// What an own entry gets: an install pins the version, an update keeps the pin.
    fn requirement(&self, d: Option<&Dependency>) -> String {
        let pin = match d {
            _ if self.action == "add" => "=",
            Some(d) => operator(&d.req),
            None => "",
        };
        format!("{pin}{}", self.version)
    }
    /// The choice of default features, when it differs from what the entry has.
    fn new_defaults(&self, d: &Dependency) -> Option<bool> {
        self.defaults.filter(|on| *on != d.defaults)
    }
    fn fields(&self, shared: bool) -> InlineTable {
        let mut fields = InlineTable::new();
        if shared {
            fields.insert("workspace", true.into());
        } else {
            fields.insert("version", format!("={}", self.version).into());
            if self.defaults == Some(false) {
                fields.insert("default-features", false.into());
            }
        }
        if !self.features.is_empty() {
            fields.insert(
                "features",
                self.features
                    .iter()
                    .cloned()
                    .collect::<toml_edit::Array>()
                    .into(),
            );
        }
        fields
    }
}
fn insert(parent: &mut Item, section: &str, key: &str, fields: InlineTable) -> Outcome<()> {
    let table = parent.as_table_like_mut().ok_or("Invalid manifest")?;
    if !table.contains_key(section) {
        table.insert(section, toml_edit::table());
    }
    let deps = table
        .get_mut(section)
        .and_then(Item::as_table_like_mut)
        .ok_or("Invalid dependencies")?;
    if deps.contains_key(key) {
        return Err(format!("{key} already exists in [{section}]"));
    }
    deps.insert(key, toml_edit::value(fields));
    Ok(())
}
fn remove(parent: &mut Item, section: &str, key: &str, shared: bool) -> bool {
    let Some(deps) = parent.get_mut(section).and_then(Item::as_table_like_mut) else {
        return false;
    };
    if shared && !deps.get(key).is_some_and(inherits) {
        return false;
    }
    deps.remove(key).is_some()
}
fn remove_uses(parent: &mut Item, key: &str) -> bool {
    let mut changed = false;
    for section in SECTIONS {
        changed |= remove(parent, section, key, true);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn a_lockfile_no_command_touched_stays_as_edited() {
        let h = MockHost::install().with_capabilities(&["project.read", "project.write"]);
        h.set_project_root(Some("/project"));
        h.add_file(LOCK, "edited by hand\n");
        let plan = Plan {
            before: Files::from([(LOCK.into(), "before\n".into())]),
            ..Default::default()
        };
        let project = h.invocation().project().unwrap();
        let task = host::begin_task("Apply", false);
        let problems = plan.restore(&project, &BTreeSet::new(), &BTreeSet::new(), 0, &task);
        assert_eq!(
            problems,
            ["Could not restore Cargo.lock. It changed during apply."]
        );
        assert_eq!(project.read_file(LOCK).unwrap(), "edited by hand\n");
    }

    #[test]
    fn a_lockfile_the_final_check_only_read_stays_as_edited() {
        let edited = "# edited by hand\n";
        let h = MockHost::install().with_capabilities(&["project.read", "project.write"]);
        h.set_project_root(Some("/project"));
        h.add_file(LOCK, edited);
        let plan = Plan {
            name: "sample".into(),
            before: Files::from([(LOCK.into(), "before\n".into())]),
            change: Some(Change::Installs {
                version: "1.1.0".into(),
                entries: vec![],
                gains: vec!["a".into()],
            }),
            uses: vec![Use {
                member: "a".into(),
                package: "0.1.0".into(),
                requirement: "=1.1.0".into(),
                promised: true,
                sources: BTreeSet::new(),
            }],
            ..Default::default()
        };
        let project = h.invocation().project().unwrap();
        let task = host::begin_task("Apply", false);
        let mut cargos = BTreeSet::new();
        let settled = plan.settle(&project, &task, &mut cargos, &mut String::new());
        assert_eq!(settled, Ok(()));
        let after = Files::from([(LOCK.into(), edited.into())]);
        assert_eq!(
            plan.check(&after).unwrap_err(),
            "Cargo locked no sample version compatible with 1.1.0."
        );
        assert!(cargos.is_empty());
        let problems = plan.restore(&project, &BTreeSet::new(), &cargos, 0, &task);
        assert_eq!(
            problems,
            ["Could not restore Cargo.lock. It changed during apply."]
        );
        assert_eq!(project.read_file(LOCK).unwrap(), edited);
    }

    #[test]
    fn an_entry_is_as_asked_in_any_form() {
        let slot = own_slot("normal", "sample").unwrap();
        let read = |entry: &str| specs(&format!("[dependencies]\n{entry}\n")).unwrap();
        let meets =
            |asked: &str, entry: &str| is_as_asked(&read(entry), &slot, read(asked).get(&slot));
        let asked = "sample = { version = '=1.1.0', features = ['a', 'b'] }";
        for entry in [
            asked,
            "sample = { version = '= 1.1.0', features = ['c', 'b', 'a'] }",
            "sample = { version = '=1.1.0', features = ['a', 'b'], default-features = true }",
            "sample.version = '=1.1.0'\nsample.features = ['a', 'b']",
        ] {
            assert!(meets(asked, entry), "{entry}");
        }
        for entry in [
            "sample = '=1.1.0'",
            "sample = { version = '1.1.0', features = ['a', 'b'] }",
            "sample = { path = 'sample', features = ['a', 'b'] }",
            "sample = { workspace = true, features = ['a', 'b'] }",
            "sample = { version = '=1.1.0', features = ['a', 'b'], default-features = false }",
            "sample = { version = '=1.1.0', features = ['a', 'b'], default_features = false }",
        ] {
            assert!(!meets(asked, entry), "{entry}");
        }
        // Gone and there.
        assert!(meets("", ""));
        assert!(!meets(asked, ""));
        assert!(!meets("", asked));
        let plain = "sample.workspace = true";
        let on = "sample = { workspace = true, default-features = true }";
        assert!(meets(plain, on));
        assert!(!meets(on, plain));
    }

    /// A workspace whose members use `sample`: member, requirement and versions.
    fn workspace(uses: &[(&str, &str, &str)]) -> Workspace {
        let h = MockHost::install().with_capabilities(&["project.read", "process:cargo"]);
        h.set_project_root(Some("/project"));
        h.add_file(ROOT, "[workspace]\n");
        let source = "registry+https://github.com/rust-lang/crates.io-index";
        let versions: BTreeSet<_> = uses.iter().flat_map(|(.., v)| v.split(", ")).collect();
        let packages = versions.iter().map(|v| {
            format!("[[package]]\nname = 'sample'\nversion = '{v}'\nsource = '{source}'\n")
        });
        h.add_file(LOCK, &packages.collect::<String>());
        let mut packages = vec![];
        for (member, req, _) in uses {
            h.add_file(
                &format!("{member}/Cargo.toml"),
                "[dependencies]\nsample = '1'\n",
            );
            packages.push(json!({"id":member,"name":member,"version":"0.1.0","manifest_path":format!("/project/{member}/Cargo.toml"),"dependencies":[
                {"name":"sample","source":source,"req":req,"features":[],"optional":false,"uses_default_features":true}]}));
        }
        let members: Vec<_> = uses.iter().map(|(member, ..)| member).collect();
        let metadata = json!({"workspace_root":"/project","workspace_members":members,"resolve":null,"packages":packages})
            .to_string();
        h.on_process("cargo", move |_, _| {
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: metadata.clone(),
                stderr: String::new(),
            })
        });
        let mut info = Workspace::load(&h.invocation().project().unwrap()).unwrap();
        for (member, _, version) in uses {
            let d = info.deps.iter_mut().find(|d| d.member == *member).unwrap();
            d.version = version.to_string();
        }
        info
    }
    /// Judges a plan for `sample`, which `a` uses at 1.0.0.
    fn quick(plan: Plan) -> bool {
        let info = workspace(&[("a", "^1", "1.0.0")]);
        let mut plan = Plan {
            name: "sample".into(),
            ..plan
        };
        plan.judge(&info, &vec![]).unwrap();
        plan.quick
    }
    /// What a change of `a` to `version` means for the other members.
    fn fates(
        version: &str,
        rewritten: Option<&str>,
        uses: &[(&str, &str, &str)],
    ) -> Vec<(String, Fate)> {
        let info = workspace(uses);
        let change = Change::Installs {
            version: version.into(),
            entries: vec![Entry {
                rewritten: rewritten.map(Into::into),
                ..Entry::own(&info.deps[0])
            }],
            gains: vec![],
        };
        let others = affected(&info, "sample", &change).unwrap();
        let named = others.into_iter().map(|(d, fate)| (d.member.clone(), fate));
        named.collect()
    }

    #[test]
    fn a_change_sorts_the_entries_nobody_selected() {
        let range = ">=1.0, <3";
        let elsewhere = Fate::Blocks { on_line: false };
        for (case, version, rewritten, uses, expected) in [
            (
                "moves",
                "1.1.0",
                None,
                &[("a", "^1", "1.0.0"), ("b", "^1", "1.0.0")][..],
                Some(("b", Fate::Moves)),
            ),
            (
                "already there",
                "1.1.0",
                None,
                &[("a", "^1", "1.0.0"), ("b", "=1.1.0", "1.1.0")],
                None,
            ),
            (
                "blocks on the new line",
                "1.1.0",
                None,
                &[("a", "^1", "1.0.0"), ("b", "=1.0.0", "1.0.0")],
                Some(("b", Fate::Blocks { on_line: true })),
            ),
            (
                "blocks on the version left",
                "1.1.0",
                None,
                &[("a", range, "2.1.0"), ("b", "^2", "2.1.0")],
                Some(("b", elsewhere)),
            ),
            (
                "beside one that is there already",
                "2.1.0",
                None,
                &[
                    ("a", range, "1.2.0"),
                    ("b", "^1.0", "1.2.0"),
                    ("c", "^2.0", "2.1.0"),
                ],
                Some(("b", Fate::Blocks { on_line: false })),
            ),
            (
                "the reverse",
                "1.2.0",
                None,
                &[
                    ("a", range, "2.1.0"),
                    ("b", "^1.0", "1.2.0"),
                    ("c", "^2.0", "2.1.0"),
                ],
                Some(("c", Fate::Blocks { on_line: false })),
            ),
            (
                "a new requirement leaves the old line alone",
                "2.0.0",
                Some("2.0.0"),
                &[("a", "^1", "1.0.0"), ("b", ">=1", "1.0.0")],
                Some(("b", Fate::MayMove)),
            ),
            (
                "a new requirement and another version than its own",
                "2.0.0",
                Some("2.0.0"),
                &[("a", "^1", "1.0.0"), ("b", ">=1", "0.9.0, 1.1.0")],
                None,
            ),
            (
                "another version is there for it",
                "2.0.0",
                Some("2.0.0"),
                &[
                    ("a", "^2", "2.1.0"),
                    ("b", range, "2.1.0"),
                    ("c", "^1", "1.0.0"),
                ],
                Some(("b", Fate::MayMove)),
            ),
            (
                "a listed version its requirement excludes",
                "1.1.0",
                None,
                &[("a", "^1", "1.0.0"), ("b", "^2", "1.0.0, 2.1.0")],
                None,
            ),
            (
                "a listed version the selected one excludes",
                "2.1.0",
                None,
                &[("a", "^2", "1.0.0, 2.0.0"), ("b", "^1", "1.0.0")],
                None,
            ),
            (
                "no version its requirement admits",
                "1.1.0",
                None,
                &[("a", "^1", "1.0.0"), ("b", "^2", "1.0.0")],
                Some(("b", Fate::Unclear)),
            ),
            (
                "an unreadable requirement",
                "1.1.0",
                None,
                &[("a", "^1", "1.0.0"), ("b", "one", "1.0.0")],
                Some(("b", Fate::Unclear)),
            ),
        ] {
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(member, fate)| (member.to_owned(), fate))
                .collect();
            assert_eq!(fates(version, rewritten, uses), expected, "{case}");
        }
    }

    #[test]
    fn a_renamed_entry_beside_the_selected_one_is_not_selected() {
        let mut info = workspace(&[("a", "^1", "1.0.0"), ("b", "=1.0.0", "1.0.0")]);
        info.deps[1].member = "a".into();
        info.deps[1].key = "old".into();
        let change = Change::Installs {
            version: "1.1.0".into(),
            entries: vec![Entry::own(&info.deps[0])],
            gains: vec![],
        };
        let others = affected(&info, "sample", &change).unwrap();
        let others: Vec<_> = others.iter().map(|(d, fate)| (&*d.key, fate)).collect();
        assert_eq!(others, [("old", &Fate::Blocks { on_line: true })]);
    }

    #[test]
    fn a_version_of_another_section_is_not_enough() {
        let lock = parse(
            &["1.1.0", "2.0.0"]
                .map(|v| {
                    format!("[[package]]\nname = 'sample'\nversion = '{v}'\nsource = 'registry+https://github.com/rust-lang/crates.io-index'\n")
                })
                .into_iter()
                .chain(["[[package]]\nname = 'a'\nversion = '0.1.0'\ndependencies = ['sample 1.1.0', 'sample 2.0.0']\n".into()])
                .collect::<String>(),
        )
        .unwrap();
        let lock = locked_versions(&lock).unwrap();
        for (requirement, member, other, version, expected) in [
            (">=1, <3", "a", "^1", "2.0.0", true),
            (">=1, <3", "a", "^1", "1.1.0", false),
            (">=1, <3", "b", "^1", "1.1.0", true),
            // Only one of the two fits its requirement, whatever the other uses.
            ("^1", "a", ">=1", "1.1.0", true),
            ("^2", "a", "^1", "1.1.0", false),
        ] {
            let entry = |member: &str, requirement: &str| Use {
                member: member.into(),
                package: "0.1.0".into(),
                requirement: requirement.into(),
                promised: true,
                sources: BTreeSet::new(),
            };
            let plan = Plan {
                uses: vec![entry("a", requirement), entry(member, other)],
                ..Default::default()
            };
            let found = plan.uses[0].found("sample", &lock);
            let new = version.parse().unwrap();
            assert_eq!(
                plan.has_version(&plan.uses[0], &found, &new),
                expected,
                "{requirement} beside {other} of {member}: {version}"
            );
        }
    }

    #[test]
    fn a_package_is_named_with_its_source_when_a_fork_has_the_version() {
        const FORK: &str = "git+https://example.org/sample#0123";
        let full = format!("{REGISTRY}#sample@1.0.0");
        let build = format!("{REGISTRY}#sample@1.0.0+a");
        for (packages, version, expected) in [
            (&[("1.0.0", REGISTRY)][..], "1.0.0", "sample@1.0.0"),
            (
                &[("1.0.0", REGISTRY), ("1.1.0", FORK)],
                "1.0.0",
                "sample@1.0.0",
            ),
            (&[("1.0.0", FORK)], "1.0.0", "sample@1.0.0"),
            (&[("1.0.0", REGISTRY), ("1.0.0", FORK)], "1.0.0", &full),
            // Cargo does not tell two versions apart by their build metadata.
            (
                &[("1.0.0+a", REGISTRY), ("1.0.0+b", FORK)],
                "1.0.0+a",
                &build,
            ),
            (&[("1.0.0", REGISTRY), ("1.0.0", FORK)], "one", "sample@one"),
        ] {
            let lock: String = packages
                .iter()
                .map(|(v, source)| {
                    format!("[[package]]\nname = 'sample'\nversion = '{v}'\nsource = '{source}'\n")
                })
                .collect();
            let lock = parse(&lock).unwrap();
            let spec = package_spec(Some(&lock), "sample", version);
            assert_eq!(spec, expected, "{packages:?}");
        }
    }

    #[test]
    fn a_crates_io_package_is_no_other_source() {
        let lock = format!(
            "[[package]]\nname = 'sample'\nversion = '1.1.0'\nsource = '{REGISTRY}'\n\
             [[package]]\nname = 'sample'\nversion = '1.2.0'\n\
             [[package]]\nname = 'other'\nversion = '1.3.0'\n"
        );
        let lock = parse(&lock).unwrap();
        let fits = |requirement| other_source_fits(&lock, "sample", requirement);
        assert!(!fits("=1.1.0"));
        assert!(fits("=1.2.0"));
        assert!(!fits("=1.3.0"));
    }

    #[test]
    fn a_package_of_an_own_source_is_not_a_patch() {
        const MAIN: &str = "git+https://example.org/sample?branch=main";
        const OTHER: &str = "git+https://example.org/other";
        let package = |version: &str, source: &str| Locked {
            version: version.into(),
            source: (!source.is_empty()).then(|| source.into()),
        };
        let range = ">=1, <3";
        for (case, requirement, sources, packages, expected) in [
            (
                "a patch beside crates.io",
                range,
                &[][..],
                [package("1.1.0", MAIN), package("2.0.0", REGISTRY)],
                &["1.1.0", "2.0.0"][..],
            ),
            (
                "an own source beside crates.io",
                range,
                &[MAIN],
                [package("1.1.0", MAIN), package("2.0.0", REGISTRY)],
                &["2.0.0"],
            ),
            (
                "a patch beside an own source",
                "=1.1.0",
                &[MAIN],
                [package("1.1.0", MAIN), package("2.0.0", MAIN)],
                &["1.1.0"],
            ),
            (
                "either could be the patch",
                range,
                &["git+https://example.org/sample?branch=feat/x"],
                [
                    package("1.1.0", "git+https://example.org/sample?branch=feat%2Fx"),
                    package("2.0.0", MAIN),
                ],
                &[],
            ),
            (
                "a patch from another repository",
                range,
                &[MAIN],
                [package("1.1.0", MAIN), package("2.0.0", OTHER)],
                &["2.0.0"],
            ),
            (
                "a folder patch beside an own source",
                range,
                &[MAIN],
                [package("1.1.0", MAIN), package("2.0.0", "")],
                &["2.0.0"],
            ),
            (
                "a named source without a package",
                range,
                &[OTHER],
                [package("1.1.0", MAIN), package("2.0.0", REGISTRY)],
                &["2.0.0"],
            ),
            (
                "one of two named sources without a package",
                range,
                &[MAIN, OTHER],
                [package("1.1.0", MAIN), package("2.0.0", "")],
                &[],
            ),
            (
                "an own folder",
                range,
                &[""],
                [package("1.1.0", ""), package("2.0.0", MAIN)],
                &[],
            ),
        ] {
            let entry = Use {
                member: "a".into(),
                package: "0.1.0".into(),
                requirement: requirement.into(),
                promised: true,
                sources: sources
                    .iter()
                    .map(|s| (!s.is_empty()).then(|| s.to_string()))
                    .collect(),
            };
            let key = ("a".into(), "0.1.0".into(), "sample".into());
            let lock = LockedVersions::from([(key, BTreeSet::from(packages))]);
            let found = entry.found("sample", &lock);
            let found: Vec<_> = found.iter().map(ToString::to_string).collect();
            assert_eq!(found, expected, "{case}");
        }
    }

    #[test]
    fn the_lockfile_is_checked_with_the_new_requirements() {
        let info = workspace(&[
            ("a", "^1", "1.0.0"),
            ("b", "=1.0.0", "1.0.0"),
            ("c", "^1", "1.0.0"),
        ]);
        let change = Change::Installs {
            version: "1.1.0".into(),
            entries: vec![Entry {
                rewritten: Some("1.1.0".into()),
                ..Entry::own(&info.deps[0])
            }],
            gains: vec!["b".into()],
        };
        let others = vec![(&info.deps[1], Fate::Updates("=1.1.0".into()))];
        let uses = uses(&info, "sample", Some(&change), &others);
        let uses: Vec<_> = uses
            .iter()
            .map(|u| (u.member.as_str(), u.requirement.as_str(), u.promised))
            .collect();
        assert_eq!(
            uses,
            [
                ("a", "1.1.0", true),
                ("b", "=1.1.0", false),
                ("c", "^1", false),
                ("b", "=1.1.0", true),
            ]
        );
    }

    #[test]
    fn an_inherited_install_promises_no_move() {
        let info = workspace(&[("a", "^1", "1.0.0")]);
        let change = Change::Expects {
            version: "1.1.0".into(),
            declaration: Entry {
                member: None,
                ..entry()
            },
            gains: vec!["b".into()],
        };
        let others = affected(&info, "sample", &change).unwrap();
        assert_eq!(others[0].1, Fate::MayMove);
    }

    #[test]
    fn an_entry_in_the_way_opens_the_review() {
        let info = workspace(&[("a", "^1", "1.0.0"), ("b", "^1", "1.0.0")]);
        for (fate, expected) in [
            (Fate::Moves, true),
            (Fate::MayMove, false),
            (Fate::Blocks { on_line: true }, false),
            (Fate::Blocks { on_line: false }, false),
            (Fate::Updates("=1.1.0".into()), false),
            (Fate::Unclear, false),
        ] {
            let mut plan = Plan {
                name: "sample".into(),
                ..records(Change::Installs {
                    version: "1.1.0".into(),
                    entries: vec![entry()],
                    gains: vec![],
                })
            };
            let case = format!("{fate:?}");
            plan.judge(&info, &vec![(&info.deps[1], fate)]).unwrap();
            assert_eq!(plan.quick, expected, "{case}");
        }
    }
    fn entry() -> Entry {
        Entry {
            member: Some("a".into()),
            kind: "normal".into(),
            key: "sample".into(),
            requirement: "^1".into(),
            installed: "1.0.0".into(),
            inheritors: 0,
            rewritten: None,
        }
    }
    fn records(change: Change) -> Plan {
        Plan {
            change: Some(change),
            ..Default::default()
        }
    }

    #[test]
    fn an_incomplete_record_opens_the_review() {
        let version = || "1.0.0".to_owned();
        let installs = |entries, gains| {
            records(Change::Installs {
                version: version(),
                entries,
                gains,
            })
        };
        let expects = |gains| {
            records(Change::Expects {
                version: version(),
                declaration: entry(),
                gains,
            })
        };
        let member = || vec!["b".to_owned()];
        let stays = |entries| records(Change::Stays { entries });
        assert!(quick(installs(vec![entry()], vec![])));
        assert!(quick(installs(vec![], member())));
        assert!(quick(expects(member())));
        assert!(quick(stays(vec![entry()])));
        let wrong: Vec<_> = [
            ("nothing recorded", Plan::default()),
            ("Installs", installs(vec![], vec![])),
            ("Expects", expects(vec![])),
            ("Stays", stays(vec![])),
            ("CargoPicks", records(Change::CargoPicks)),
        ]
        .into_iter()
        .filter_map(|(kind, plan)| quick(plan).then_some(kind))
        .collect();
        assert_eq!(wrong, [""; 0]);
    }

    #[test]
    fn a_declaration_that_does_more_opens_the_review() {
        let declares = |paths: &[&str], commands| Plan {
            edits: paths
                .iter()
                .map(|path| (path.to_string(), String::new()))
                .collect(),
            commands,
            ..records(Change::Declares {
                version: "1.0.0".into(),
            })
        };
        assert!(quick(declares(&[ROOT], vec![])));
        assert!(!quick(declares(&[], vec![])), "no edit");
        assert!(!quick(declares(&["a/Cargo.toml"], vec![])), "a member");
        assert!(!quick(declares(&[ROOT, "a/Cargo.toml"], vec![])), "both");
        let command = words(&["update", "-p", "sample"]);
        assert!(!quick(declares(&[ROOT], vec![command])), "a command");
    }

    #[test]
    fn an_edit_by_hand_is_told_from_cargos() {
        const MANIFEST: &str = "[package]\nname = 'a'\n\n[a.b]\nx = 1\n\n[dependencies]\nsample = '1.0'\nother = { version = '1.0', optional = true }\n\n[features]\nf = [\n  'other',\n]\n";
        const TEXT: &str = "[package.metadata]\ntext = \"\"\"\none\ntwo\"\"\"\n";
        let swap = |old: &str, new: &str| {
            assert!(MANIFEST.contains(old), "{old}");
            MANIFEST.replacen(old, new, 1)
        };
        let commented = |text: &str| format!("# by hand\n{text}");
        let crlf = |text: &str| text.replace('\n', "\r\n");
        let same = || MANIFEST.to_owned();
        let open = || MANIFEST.trim_end().to_owned();
        let above = format!("[a]\n{MANIFEST}");
        let empty = format!("{MANIFEST}[empty]\n");
        let with_text = format!("{MANIFEST}{TEXT}");
        // Cargo keeps the line ends inside a string.
        let kept = format!(
            "{MANIFEST}{}",
            TEXT.replace("one\n", "one\r\n")
                .replace("\"\"\"\no", "\"\"\"\r\no")
        );
        for (case, before, after, altered) in [
            ("a comment", same(), commented(MANIFEST), false),
            (
                "another entry",
                same(),
                swap("other =", "new = '1.0'\nother ="),
                false,
            ),
            ("an empty table", same(), empty.clone(), false),
            ("another value", same(), swap("x = 1", "x = 2"), false),
            (
                "a comment in CRLF",
                crlf(MANIFEST),
                crlf(&commented(MANIFEST)),
                false,
            ),
            ("LF to CRLF", same(), crlf(MANIFEST), false),
            (
                "CRLF to LF and a comment",
                crlf(MANIFEST),
                commented(MANIFEST),
                false,
            ),
            (
                "a line end and a comment",
                open(),
                commented(MANIFEST),
                false,
            ),
            ("unreadable before", "[".into(), same(), false),
            ("unreadable after", same(), "[".into(), false),
            (
                "the entry",
                same(),
                swap("sample = '1.0'", "sample = '=1.1.0'"),
                true,
            ),
            ("a new entry", swap("sample = '1.0'\n", ""), same(), true),
            (
                "the features",
                same(),
                swap("  'other',\n", "  'other',\n  'x',\n"),
                true,
            ),
            (
                "new features",
                swap("\n[features]\nf = [\n  'other',\n]\n", ""),
                same(),
                true,
            ),
            ("a table gone", empty.clone(), same(), true),
            (
                "a nested key gone",
                swap("x = 1", "x = 1\ny = 2"),
                same(),
                true,
            ),
            (
                "a key of an inline table gone",
                same(),
                swap(", optional = true", ""),
                true,
            ),
            ("a header gone", above.clone(), same(), true),
            (
                "a table to a value",
                format!("top = 1\n{empty}"),
                format!("empty = 1\ntop = 1\n{MANIFEST}"),
                true,
            ),
            ("CRLF to LF", crlf(MANIFEST), same(), true),
            ("CRLF to LF and a string", crlf(&with_text), kept, true),
            ("a last line end", open(), same(), true),
        ] {
            let result = altered_by_cargo(&before, &after, &[["dependencies", "sample"]]);
            assert_eq!(result, altered, "{case}");
        }
    }
}
