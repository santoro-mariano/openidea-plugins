const WORKSPACE = ":workspace";
function searchFilter(text) {
  const terms = { name: new Set(), keyword: new Set(), category: new Set() };
  let pending;
  for (const token of text.toLowerCase().match(/\S+/g) || []) {
    const prefix = /^(name|keyword|category):/.exec(token);
    if (prefix && pending) break;
    const key = prefix?.[1] || pending || "name";
    const value = prefix ? token.slice(prefix[0].length) : token;
    pending = value ? undefined : key;
    if (value) terms[key].add(value);
  }
  return {
    query: [...terms.name].join(" "),
    keywords: [...terms.keyword].sort(),
    categories: [...terms.category].sort(),
    pending,
  };
}
function catalog(data, results, updates, scope, query) {
  const direct = new Map(),
    indirect = new Map();
  const criteria = searchFilter(query);
  const terms = criteria.query.split(" ");
  const byName = !criteria.keywords.length && !criteria.categories.length;
  const registryNames = byName ? null : new Set(results.map((r) => r.name));
  const matches = (name) =>
    !criteria.pending &&
    (byName || registryNames.has(name)) &&
    terms.every((term) => name.toLowerCase().includes(term));
  const root = scope === WORKSPACE;
  const byScope = (row) => (root ? row.shared : !scope || row.member === scope);
  const key = (row) => (root ? row.key : row.name);
  for (const dep of root ? data.workspaceDeps : data.deps) {
    if (
      !(matches(dep.name) || (root && byName && matches(dep.key))) ||
      !byScope(dep)
    )
      continue;
    if (!direct.has(key(dep)))
      direct.set(key(dep), { name: dep.name, key: key(dep), refs: [] });
    direct.get(key(dep)).refs.push(dep);
  }
  const updateSpecs = new Set();
  for (const row of updates) {
    if (byScope(row) && direct.has(key(row))) {
      const entry = direct.get(key(row));
      entry.latest = row.latest;
      const published = Date.parse(row.installedAt);
      if (Number.isFinite(published) && published < (entry.oldest ?? Infinity))
        entry.oldest = published;
      updateSpecs.add(row.name + "@" + row.version);
    }
  }
  for (const dep of root ? [] : data.transitive) {
    if (
      !matches(dep.name) ||
      direct.has(dep.name) ||
      (scope && !dep.members.includes(scope))
    )
      continue;
    const key = dep.name + "@" + dep.version;
    if (!indirect.has(key)) indirect.set(key, { ...dep, parents: [] });
    const parents = indirect.get(key).parents;
    if (!parents.includes(dep.parent)) parents.push(dep.parent);
  }
  const installedNames = new Set([
    ...direct.keys(),
    ...Array.from(direct.values(), (row) => row.name),
    ...Array.from(indirect.values(), (r) => r.name),
  ]);
  const alphabetical = (a, b) => a.name.localeCompare(b.name);
  return {
    updateSpecs: [...updateSpecs],
    installed: Array.from(direct.values()).sort(
      (a, b) =>
        Number(!!b.latest) - Number(!!a.latest) ||
        (a.oldest ?? Infinity) - (b.oldest ?? Infinity) ||
        alphabetical(a, b),
    ),
    available: results.filter(
      (r) => !installedNames.has(r.name) && matches(r.name),
    ),
    transitive: Array.from(indirect.values()).sort(alphabetical),
  };
}
function featureChoices(names, enabled, selected, defaults = []) {
  const locked = new Set([...enabled, ...defaults]);
  return names
    .filter((n) => n !== "default")
    .sort()
    .map((name) => ({
      name,
      source: enabled.includes(name)
        ? "Manifest"
        : locked.has(name)
          ? "Default"
          : "",
      locked: locked.has(name),
      checked: locked.has(name) || selected.includes(name),
    }));
}
function primaryAction(dep, version) {
  if (!dep) return "Install";
  if (!dep.version || dep.version === version) return "Apply features";
  return version.localeCompare(dep.version, "en", { numeric: true }) < 0 &&
    !dep.version.startsWith(version + "-")
    ? "Downgrade"
    : "Update";
}
function hasChanges(dep, version, defaults, added) {
  return (
    !dep ||
    dep.version !== version ||
    dep.defaults !== defaults ||
    added.length > 0
  );
}
function featureGroups(choices) {
  const groups = { enabled: [], available: [] };
  for (const choice of choices) {
    groups[choice.checked ? "enabled" : "available"].push(choice);
  }
  return groups;
}
function canEditInstalled(dep, version, versions) {
  return Boolean(
    dep?.shared &&
    !dep.target &&
    dep.registry !== false &&
    dep.version !== version &&
    versions.some((entry) => entry.version === dep.version),
  );
}
function versionStatus(dep, selection, workspace = false) {
  if (workspace)
    return {
      declared: Boolean(dep),
      installed: false,
      text: dep ? "Declared " + dep.req : "",
    };
  if (dep?.version)
    return {
      declared: false,
      installed: true,
      text: "Installed " + dep.version,
    };
  if (dep)
    return { declared: false, installed: false, text: "Requires " + dep.req };
  return {
    declared: false,
    installed: false,
    text: selection.parents ? "Transitive " + selection.version : "",
  };
}
function installChoices(hasWorkspace, dep, local) {
  return Boolean(hasWorkspace && !dep && !local);
}
function dependencySource(refs) {
  if (!refs?.length) return "";
  if (refs.every((ref) => ref.shared)) return "Workspace";
  return refs.some((ref) => ref.shared) ? "Mixed" : "Direct";
}
function sourceBadge(data, scope, refs) {
  if (!data.hasWorkspace || scope === WORKSPACE) return "";
  const source = dependencySource(refs);
  if (source === "Workspace" && !Object.hasOwn(data.members, scope)) return "";
  return source;
}
// The same compatibility lines as `same_line` in the plugin. This only colors the
// update arrow: the plugin decides what needs a review.
function isBreaking(from, to) {
  const line = (version) => {
    const [major, minor, patch] = version.split(/[-+]/)[0].split(".");
    return major !== "0" ? major : minor !== "0" ? "0." + minor : "0.0." + patch;
  };
  return Boolean(from && to) && from.split(", ").some((v) => line(v) !== line(to));
}
