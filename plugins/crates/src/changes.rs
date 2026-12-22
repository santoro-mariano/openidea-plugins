use super::*;
use serde::Deserialize;
use std::cmp::Ordering;
use toml_edit::{DocumentMut, InlineTable, Item};
use workspace::{
    Declaration, Dependency, LOCK, ROOT, admits, disk_text, inherits, locked, parse, same_line,
    section,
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
    /// The manifests each `cargo add` or `cargo remove` may write, by its place in `commands`.
    writes: BTreeMap<usize, Vec<String>>,
    /// Every `cargo add` gives an entry of one crate the new requirement, so
    /// only the last one has to resolve.
    requirements: bool,
    /// Crate and version to lock once the commands have resolved the change.
    precise: Option<(String, semver::Version)>,
    /// Versions on other lines that the chosen entries leave, moved after `precise`.
    leaves: Vec<semver::Version>,
    /// The crate a change of one crate is about.
    name: String,
    /// What the change does to that crate. Without it the review opens.
    change: Option<Change>,
    /// The change may apply without the review dialog, unless a cooldown is set.
    quick: bool,
    /// The sentence that names who else the change moves.
    moves: String,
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
    /// The version the rest of the workspace is compared with.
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
    fn gains(&self) -> &[String] {
        match self {
            Self::Installs { gains, .. } | Self::Expects { gains, .. } => gains,
            Self::Declares { .. } | Self::Stays { .. } | Self::CargoPicks => &[],
        }
    }
}
/// A `cargo add` that gives one entry its new requirement.
struct Add {
    manifest: String,
    cmd: Vec<String>,
    /// The entry has this requirement already, so the command may write nothing.
    holds: bool,
}
impl Add {
    /// Writes the requested version and choices to an own entry, or adds one.
    fn choices(info: &Workspace, r: &Request, member: &str, d: Option<&Dependency>) -> Self {
        let pin = match d {
            _ if r.action == "add" => "=",
            Some(d) => operator(&d.req),
            None => "",
        };
        let requirement = format!("{pin}{}", r.version);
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
        Self {
            manifest: info.members[member].clone(),
            cmd,
            holds: d.is_some_and(|d| same_requirement(&d.req, &requirement)),
        }
    }
    /// Writes `requirement` to the entry and keeps the rest of it.
    fn requirement(info: &Workspace, d: &Dependency, requirement: &str) -> Self {
        let mut cmd = words(&["add", &format!("{}@{requirement}", d.name)]);
        if d.kind != "normal" {
            cmd.push(format!("--{}", d.kind));
        }
        cmd.extend(words(&["-p", &d.member]));
        Self {
            manifest: info.members[&d.member].clone(),
            cmd,
            holds: false,
        }
    }
}
/// A dependency entry the change writes or moves.
struct Entry {
    /// The member that holds it, or `None` for the workspace declaration.
    member: Option<String>,
    requirement: String,
    installed: String,
    /// The user chose it. Another one has to change too, or may block the change.
    asked: bool,
    /// How many members inherit it, for the workspace declaration.
    inheritors: usize,
    /// The requirement written instead, when the old one excludes the version.
    rewritten: Option<String>,
}
impl Entry {
    fn own(d: &Dependency) -> Self {
        Self {
            member: Some(d.member.clone()),
            requirement: d.req.clone(),
            installed: d.version.clone(),
            asked: true,
            inheritors: 0,
            rewritten: None,
        }
    }
    fn workspace(d: &Declaration) -> Self {
        Self {
            member: None,
            requirement: d.req.clone(),
            installed: d.version.clone(),
            asked: true,
            inheritors: d.inheritors.len(),
            rewritten: None,
        }
    }
    /// A `=` or `~` that several members share and this change replaces.
    fn shared_pin(&self) -> bool {
        self.rewritten.is_some() && self.inheritors > 1 && !operator(&self.requirement).is_empty()
    }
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
struct Review {
    title: String,
    summary: String,
    inheritors: BTreeSet<String>,
    /// Members the summary names as moving, so it does not repeat them.
    named: BTreeSet<String>,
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
    let moves = plan.judge(&info, &review.named)?;
    if !moves.is_empty() {
        let space = if review.summary.is_empty() { "" } else { ". " };
        review.summary = review.summary.trim_end_matches('.').to_owned() + space + &moves;
    }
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
    for cmd in &plan.commands {
        output.push(format!("$ cargo {}", cmd.join(" ")));
        if plan.edits.is_empty() {
            let mut args = cmd.clone();
            args.push("--dry-run".into());
            output.push(cargo(project, &args)?.stderr.trim().to_owned());
        }
    }
    if let Some((name, version)) = &plan.precise {
        output.push(format!("$ cargo update -p {name} --precise {version}"));
        for old in &plan.leaves {
            output.push(format!(
                "$ cargo update -p {name}@{old} --precise {version}"
            ));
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
        "quick":plan.skips_review(),"moves":plan.moves});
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
        let allowed: BTreeSet<_> = info
            .candidates()
            .filter(|d| {
                scope.is_empty() || d.member == scope || (scope == ":workspace" && d.shared)
            })
            .map(|d| format!("{}@{}", d.name, d.version))
            .collect();
        if r.specs.is_empty() || !info.files.contains_key(LOCK) {
            return Err("Choose available updates with a lockfile.".into());
        }
        let mut cmd = words(&["update"]);
        let mut seen = BTreeSet::new();
        for spec in &r.specs {
            if !allowed.contains(spec) {
                return Err("Dependencies changed. Refresh and preview again.".into());
            }
            if seen.insert(spec) {
                cmd.extend(words(&["-p", spec]));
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

    fn dependency(&mut self, info: &Workspace, r: &Request, review: &mut Review) -> Outcome<()> {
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
                    self.change = Some(Change::Declares {
                        version: version.clone(),
                    });
                }
                ("update", Some(d), false)
                    if d.registry
                        && !d.inheritors.is_empty()
                        && !d.version.is_empty()
                        && !d.version.contains(',') =>
                {
                    let rewritten = self.shared_update(info, d, version)?;
                    let inheritors: Vec<_> = d.inheritors.iter().map(String::as_str).collect();
                    let lock = format!("Cargo.lock for {}.", inheritors.join(", "));
                    review.summary = match &rewritten {
                        Some(new) => format!(
                            "Change the workspace requirement of {name} from {} to {new} and update {lock}",
                            d.req
                        ),
                        None => format!("Update {lock}"),
                    };
                    review.named.clone_from(&d.inheritors);
                    self.change = Some(Change::Installs {
                        version: version.clone(),
                        entries: vec![Entry {
                            rewritten,
                            ..Entry::workspace(d)
                        }],
                        gains: vec![],
                    });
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
            self.change = Some(change);
            return Ok(());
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
            // Cargo also drops a root declaration that no member inherits any more.
            self.writes.insert(
                self.commands.len(),
                vec![info.members[member].clone(), ROOT.into()],
            );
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
    /// Judges a change by what its builder recorded, the lockfile and the
    /// workspace, never by the request: it is quick only when nothing goes back,
    /// leaves its compatibility line, reaches a member that was not asked for or
    /// replaces a pin that several members share.
    /// Returns who else moves, without the members in `named`.
    fn judge(&mut self, info: &Workspace, named: &BTreeSet<String>) -> Outcome<String> {
        let Some(change) = &self.change else {
            return Ok(String::new());
        };
        let name = self.name.as_str();
        let (entries, gains) = (change.entries(), change.gains());
        let complete = change.is_complete(self);
        let Some(version) = change.version() else {
            self.quick = complete && entries.iter().all(|e| plain(&e.requirement));
            return Ok(String::new());
        };
        let (Ok(new), Some(lock)) = (semver::Version::parse(version), info.files.get(LOCK)) else {
            return Ok(String::new());
        };
        let held: Vec<_> = locked(lock, name, &new)?
            .into_iter()
            .filter_map(|v| Some((semver::Version::parse(&v).ok()?, v)))
            .collect();
        let not_newer = |v: &semver::Version| v.cmp_precedence(&new) != Ordering::Greater;
        let old: Vec<_> = held
            .iter()
            .filter(|(v, _)| v.cmp_precedence(&new) != Ordering::Equal)
            .map(|(_, text)| text.as_str())
            .collect();
        self.quick = complete
            && new.pre.is_empty()
            && entries.iter().all(|e| {
                e.asked
                    && !e.shared_pin()
                    && plain(&e.requirement)
                    && semver::Version::parse(&e.installed)
                        .is_ok_and(|v| same_line(&v, &new) && not_newer(&v))
            })
            && held.iter().all(|(v, _)| not_newer(v))
            && (gains.is_empty() || old.is_empty());
        // Declaring at the root alone resolves nothing, so it moves nobody.
        let resolves = !(entries.is_empty() && gains.is_empty());
        if !resolves {
            return Ok(String::new());
        }
        let asked = |member: &String| {
            gains.contains(member) || entries.iter().any(|e| e.member.as_ref() == Some(member))
        };
        let mut others = BTreeSet::new();
        let mut unclear = String::new();
        for d in &info.deps {
            if d.name != name || !d.registry || asked(&d.member) {
                continue;
            }
            let mut versions = d
                .version
                .split(", ")
                .filter(|v| admits(&d.req, v))
                .peekable();
            if versions.peek().is_none() {
                self.quick = false;
                unclear.push_str(&format!(
                    "{name} in {} ({}) requires {}, but its installed version is not known. Cargo may change it too. ",
                    d.member,
                    section(&d.kind)?,
                    d.req
                ));
            } else if versions.any(|v| old.contains(&v)) {
                others.insert(d.member.as_str());
            }
        }
        let sentence = |members: &BTreeSet<&str>| {
            if members.is_empty() {
                return String::new();
            }
            let members: Vec<_> = members.iter().copied().collect();
            format!("Also moves {name} to {new} in {}.", members.join(", "))
        };
        if others.is_empty() && info.used_by_dependencies(name, &old) {
            self.moves = format!("Dependencies of dependencies move to {name} {new} too.");
            return Ok(unclear + &self.moves);
        }
        self.moves = sentence(&others);
        others.retain(|member| !named.contains(*member));
        Ok((unclear + &sentence(&others)).trim_end().to_owned())
    }
    /// Moves the workspace's version and returns the requirement it had to write.
    fn shared_update(
        &mut self,
        info: &Workspace,
        d: &Declaration,
        version: &str,
    ) -> Outcome<Option<String>> {
        let Some(requirement) = new_requirement(&d.req, version)? else {
            self.commands
                .push(precise(&format!("{}@{}", d.name, d.version), version));
            return Ok(None);
        };
        self.edit(info, ROOT, |doc| set_requirement(doc, &d.key, &requirement))?;
        self.lock_later(&d.name, version)?;
        Ok(Some(requirement))
    }
    /// Changes the chosen entries together, whatever their order. `cargo add`
    /// gives an own entry its requirement and choices. An inherited one keeps
    /// `workspace = true`: the member gets its choices, the lockfile its version.
    fn member_change(
        &mut self,
        info: &Workspace,
        r: &Request,
        refs: &[&Dependency],
        review: &mut Review,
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
                entries.push(Entry::own(dep));
                if !dep.registry {
                    return Err(REPLACE.into());
                }
                if dep.shared {
                    self.choose_features(info, r, dep)?;
                } else if dep.target.is_none() && dep.key == dep.name {
                    adds.push(Add::choices(info, r, member, Some(dep)));
                    continue;
                } else if version.is_empty()
                    || !r.features.is_empty()
                    || r.new_defaults(dep).is_some()
                    || new_requirement(&dep.req, version)?.is_some()
                {
                    let edit = dep.target.is_some();
                    return Err(if edit { TARGET } else { REPLACE }.into());
                }
                installed.insert(dep.version.as_str());
            }
            if !known {
                if !installs {
                    return Err("Choose a version of an installed dependency".into());
                }
                gains.push(member.clone());
                adds.push(Add::choices(info, r, member, None));
            }
        }
        if !version.is_empty() && !installs {
            adds.extend(blocking(info, r, refs, &mut entries, review)?);
        }
        self.change = Some(if !version.is_empty() {
            Change::Installs {
                version: version.into(),
                entries,
                gains,
            }
        } else if gains.is_empty() {
            Change::Stays { entries }
        } else {
            Change::CargoPicks
        });
        if version.is_empty() || installs {
            self.add_all(adds);
            return Ok(());
        }
        if !adds.is_empty() {
            self.add_all(adds);
            self.requirements = true;
            // Cargo keeps an inherited entry on another line that its requirement admits.
            let new = semver::Version::parse(version).map_err(|_| "Invalid version")?;
            self.leaves = installed
                .into_iter()
                .filter_map(|v| semver::Version::parse(v).ok())
                .filter(|v| !same_line(v, &new))
                .collect();
            return self.lock_later(&r.name, version);
        }
        for from in installed {
            let spec = if from.is_empty() || from.contains(',') {
                r.name.clone()
            } else {
                format!("{}@{from}", r.name)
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
        adds.sort_by_key(|add| !add.holds);
        for add in adds {
            self.writes.insert(self.commands.len(), vec![add.manifest]);
            self.commands.push(add.cmd);
        }
    }
    fn lock_later(&mut self, name: &str, version: &str) -> Outcome<()> {
        let version = semver::Version::parse(version).map_err(|_| "Invalid version")?;
        self.precise = Some((name.into(), version));
        Ok(())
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
        // and a manifest once a command that names it has.
        let mut cargos = BTreeSet::new();
        let result: Outcome<()> = (|| {
            for (path, content) in &self.edits {
                replace(project, path, &self.before[path], content)?;
                written.insert(path);
            }
            for (place, cmd) in self.commands.iter().enumerate() {
                cargos.insert(LOCK);
                cargos.extend(
                    self.writes
                        .get(&place)
                        .into_iter()
                        .flatten()
                        .map(String::as_str),
                );
                let step = self
                    .unfinished(place)
                    .map(|path| (path, disk_text(project, path)));
                match (run(project, cmd, task), step) {
                    (Ok(text), _) => output.push_str(&text),
                    // It wrote its requirement; the ones still to come may block it.
                    (Err(Failure::Code(_)), Some((path, Ok(before))))
                        if disk_text(project, path).is_ok_and(|now| now != before) => {}
                    (Err(failure), _) => return Err(failure.into()),
                }
            }
            if let Some((name, version)) = &self.precise {
                let lock = disk_text(project, LOCK)?;
                let from = locked(&lock, name, version)?
                    .into_iter()
                    .next()
                    .ok_or_else(|| {
                        format!("Cargo locked no {name} version compatible with {version}.")
                    })?;
                let version = version.to_string();
                if from != version {
                    let cmd = precise(&format!("{name}@{from}"), &version);
                    output.push_str(&run(project, &cmd, task)?);
                }
                for old in &self.leaves {
                    let lock = disk_text(project, LOCK)?;
                    if locked(&lock, name, old)?.contains(&old.to_string()) {
                        let cmd = precise(&format!("{name}@{old}"), &version);
                        output.push_str(&run(project, &cmd, task)?);
                    }
                }
            }
            Ok(())
        })();
        let mut error = result.err();
        if let Some(reason) = &mut error {
            for problem in self.restore(project, &written, &cargos, task) {
                reason.push('\n');
                reason.push_str(&problem);
            }
        }
        let after = self.snapshot(project);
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
            Err(e) => {
                error = Some(error.map_or(e.clone(), |reason| format!("{reason}\n{e}")));
                String::new()
            }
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
        let moves = if error.is_none() {
            self.moves.as_str()
        } else {
            ""
        };
        let changes: String = changes.chars().take(60000).collect();
        Ok(json!({"diff":changes,"error":error,"moves":moves,"undo":undo,"unchanged":unchanged}))
    }
    /// The manifest of a `cargo add` that may fail to resolve, because a later
    /// one still has to change its own requirement of the same crate.
    fn unfinished(&self, place: usize) -> Option<&String> {
        let is_add = |cmd: &Vec<String>| cmd[0] == "add";
        if !self.requirements
            || !is_add(&self.commands[place])
            || !self.commands[place + 1..].iter().any(is_add)
        {
            return None;
        }
        self.writes.get(&place)?.first()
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
                    (before != after || path == LOCK)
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
            // Cargo's writes are known only from the file. Any other file must
            // still hold our own text, or it was edited by hand.
            let restored = current.and_then(|current| {
                let ours = self.edits.get(path).unwrap_or(before);
                let expected = if cargos.contains(path.as_str()) {
                    &current
                } else {
                    ours
                };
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

/// One `=`, `^` or `~` requirement. Lists, wildcards and ranges open the review.
fn plain(requirement: &str) -> bool {
    use semver::Op::{Caret, Exact, Tilde};
    semver::VersionReq::parse(requirement).is_ok_and(
        |r| matches!(r.comparators.as_slice(), [c] if matches!(c.op, Exact | Caret | Tilde)),
    )
}

/// The entries nobody chose that keep the crate from reaching the new version:
/// Cargo has one version per compatibility line, and their requirement excludes
/// it. A plain one changes too, the others stay, and the review names them all.
fn blocking(
    info: &Workspace,
    r: &Request,
    refs: &[&Dependency],
    entries: &mut Vec<Entry>,
    review: &mut Review,
) -> Outcome<Vec<Add>> {
    let new = semver::Version::parse(&r.version).map_err(|_| "Invalid version")?;
    let mut adds = vec![];
    let mut notes = vec![];
    for dep in refs {
        let chosen = r.members.contains(&dep.member) && dep.kind == r.kind;
        let on_line = dep
            .version
            .split(", ")
            .filter(|v| admits(&dep.req, v))
            .any(|v| semver::Version::parse(v).is_ok_and(|v| same_line(&v, &new)));
        if chosen || !dep.registry || !on_line {
            continue;
        }
        let Some(requirement) = new_requirement(&dep.req, &r.version)? else {
            continue;
        };
        let (name, member, section) = (&dep.name, &dep.member, section(&dep.kind)?);
        if dep.shared || dep.target.is_some() || dep.key != *name {
            let file = if dep.shared {
                "the root Cargo.toml"
            } else {
                &info.members[member]
            };
            notes.push(format!(
                "{name} in {member} ({section}) requires {} and stays as it is. If Cargo refuses this update, change it in {file}.",
                dep.req
            ));
        } else {
            notes.push(format!(
                "Also updates {name} in {member} ({section}) from {} to {requirement}.",
                dep.req
            ));
            adds.push(Add::requirement(info, dep, &requirement));
        }
        entries.push(Entry {
            asked: false,
            ..Entry::own(dep)
        });
    }
    review.summary = notes.join(" ");
    Ok(adds)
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
    for section in [
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "dev_dependencies",
        "build_dependencies",
    ] {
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
        let problems = plan.restore(&project, &BTreeSet::new(), &BTreeSet::new(), &task);
        assert_eq!(
            problems,
            ["Could not restore Cargo.lock. It changed during apply."]
        );
        assert_eq!(project.read_file(LOCK).unwrap(), "edited by hand\n");
    }

    /// Judges a plan for `sample`, which `a` uses at 1.0.0.
    fn quick(plan: Plan) -> bool {
        let h = MockHost::install().with_capabilities(&["project.read", "process:cargo"]);
        h.set_project_root(Some("/project"));
        h.add_file(ROOT, "[workspace]\nmembers = ['a']\n");
        h.add_file("a/Cargo.toml", "[dependencies]\nsample = '1'\n");
        let source = "registry+https://github.com/rust-lang/crates.io-index";
        h.add_file(
            LOCK,
            &format!(
                "[[package]]\nname = 'a'\nversion = '0.1.0'\ndependencies = ['sample']\n[[package]]\nname = 'sample'\nversion = '1.0.0'\nsource = '{source}'\n"
            ),
        );
        let metadata = json!({"workspace_root":"/project","workspace_members":["a"],"resolve":null,"packages":[
            {"id":"a","name":"a","version":"0.1.0","manifest_path":"/project/a/Cargo.toml","dependencies":[
                {"name":"sample","source":source,"req":"^1","features":[],"optional":false,"uses_default_features":true}]}]})
        .to_string();
        h.on_process("cargo", move |_, _| {
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: metadata.clone(),
                stderr: String::new(),
            })
        });
        let info = Workspace::load(&h.invocation().project().unwrap()).unwrap();
        let mut plan = Plan {
            name: "sample".into(),
            ..plan
        };
        plan.judge(&info, &BTreeSet::new()).unwrap();
        plan.quick
    }
    fn entry() -> Entry {
        Entry {
            member: Some("a".into()),
            requirement: "^1".into(),
            installed: "1.0.0".into(),
            asked: true,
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
}
