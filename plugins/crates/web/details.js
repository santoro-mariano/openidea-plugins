const tabs = Array.from($("tabs").children);
function showTab(tab) {
  const editingMembers = atRoot() && tab === $("tabMembers");
  $("memberActions").hidden = !editingMembers;
  $("versionAction").hidden = editingMembers;
  for (const button of tabs) {
    const active = button === tab;
    button.setAttribute("aria-selected", String(active));
    button.tabIndex = active ? 0 : -1;
    $(button.getAttribute("aria-controls")).hidden = !active;
  }
  $("content").scrollTop = 0;
  $("featureList").scrollTop = 0;
}
for (const tab of tabs) tab.onclick = () => showTab(tab);
$("tabs").onkeydown = (event) => {
  const visible = tabs.filter((tab) => !tab.hidden);
  const index = visible.indexOf(event.target);
  const next = {
    ArrowLeft: (index + visible.length - 1) % visible.length,
    ArrowRight: (index + 1) % visible.length,
    Home: 0,
    End: visible.length - 1,
  }[event.key];
  if (next === undefined) return;
  event.preventDefault();
  showTab(visible[next]);
  visible[next].focus();
};
function box(name, on, locked = false, note = "") {
  const label = document.createElement("label"),
    input = document.createElement("input");
  input.type = "checkbox";
  input.checked = on;
  input.disabled = locked;
  input.value = name;
  const text = document.createElement("span");
  text.textContent = name;
  label.append(input, text);
  if (note) {
    const detail = document.createElement("small");
    detail.textContent = note;
    label.append(detail);
  }
  return label;
}
function crateUrl(value) {
  if (
    typeof value !== "string" ||
    value.length > 8192 ||
    !/^https?:\/\//i.test(value) ||
    /[\s\\]/.test(value)
  )
    return;
  try {
    const url = new URL(value);
    if (!url.username && !url.password && url.href.length <= 8192)
      return url.href;
  } catch {
    return;
  }
}
function crateLink(url, label) {
  const link = document.createElement("a");
  link.href = url;
  link.textContent = label;
  link.title = url;
  link.onclick = (event) => {
    event.preventDefault();
    openidea.postMessage("docs:" + url);
  };
  return link;
}
const compactDownloads = new Intl.NumberFormat("en-US", {
  notation: "compact",
  maximumFractionDigits: 2,
});
function downloadField(id, count) {
  const valid = Number.isSafeInteger(count) && count >= 0;
  $(id).hidden = $(id + "Label").hidden = !valid;
  $(id).textContent = valid ? count.toLocaleString("en-US") : "";
  return valid;
}
function metadata({
  description,
  docs,
  homepage,
  repository,
  categories,
  downloads,
}) {
  const total = $("downloadLine");
  total.hidden = !downloadField("totalDownloads", downloads);
  $("downloadCount").textContent = total.hidden
    ? ""
    : compactDownloads.format(downloads);
  total.title = total.hidden
    ? ""
    : $("totalDownloads").textContent + " total downloads";
  total.setAttribute("aria-label", total.title);
  const info = $("info");
  info.replaceChildren();
  function field(title, value) {
    if (!value) return;
    const term = document.createElement("dt"),
      detail = document.createElement("dd");
    term.textContent = title;
    detail.append(value);
    info.append(term, detail);
  }
  $("description").textContent = description || "";
  const pills = $("categories");
  pills.replaceChildren();
  for (const slug of Array.isArray(categories) ? categories : []) {
    if (typeof slug !== "string" || !slug) continue;
    const pill = document.createElement("button");
    pill.textContent = slug;
    pill.title = "Filter by category: " + slug;
    pill.onclick = () => {
      const text = queryText();
      if (!searchFilter(text).categories.includes(slug))
        $("query").value = (text + " category:" + slug).trim();
      $("query").focus();
      submitSearch();
    };
    pills.append(pill);
  }
  pills.hidden = !pills.children.length;
  field("Description", description);
  const links = $("crateLinks");
  links.replaceChildren();
  for (const [label, value, title = label] of [
    ["Docs", docs, "Documentation"],
    ["Homepage", homepage],
    ["Repository", repository],
  ]) {
    const url = crateUrl(value);
    if (!url) continue;
    links.append(crateLink(url, label));
    field(title, crateLink(url, url));
  }
  links.hidden = !links.children.length;
  field("Required by", selection.parents?.join(", "));
  for (const d of selection.refs || []) {
    if (atRoot()) {
      field("Declaration", d.key + " · " + d.req);
      field("Features", d.features.join(", "));
      continue;
    }
    field(
      d.member,
      [
        d.kind,
        d.req,
        d.version || "Unresolved",
        d.shared ? "Workspace" : "",
        ...d.features,
      ]
        .filter(Boolean)
        .join(" · "),
    );
  }
  if (!info.children.length) field("Crate", selection.name);
}
function filterFlags() {
  const query = $("filter").value.trim().toLowerCase();
  let visible = 0;
  for (const input of $("features").querySelectorAll("input")) {
    input.parentElement.hidden = !input.value.toLowerCase().includes(query);
    if (!input.parentElement.hidden) visible++;
  }
  $("featureMessage").textContent = !versions.length
    ? pendingDetails && !detailError
      ? "Loading features…"
      : data.cooldown && !detailError
        ? "No releases within the cutoff."
        : "Feature information unavailable."
    : query && !visible
      ? "No matching features."
      : !visible && $("bundle").hidden
        ? "This version has no features."
        : "";
}
function current() {
  if (atRoot()) return selection?.refs?.[0];
  const members = checked("members");
  return selection?.refs?.find(
    (d) => members.includes(d.member) && d.kind === $("kind").value,
  );
}
function versionInfo(dep, entry) {
  const source = dep ?? selection.refs?.[0] ?? selection;
  const origin = source.git
    ? "git"
    : source.registry === false
      ? "local"
      : "registry";
  const key = origin + ":" + selection.name + "@" + $("version").value;
  const authors = data.authors?.[key]?.join(", ");
  for (const [id, value] of [
    ["authors", authors],
    ["publishedBy", origin === "registry" && entry?.publishedBy],
  ]) {
    $(id).hidden = $(id + "Label").hidden = !value;
    $(id).textContent = value || "";
  }
  if (downloadField("versionDownloads", entry?.downloads))
    $("versionDownloadsLabel").textContent = "Version " + entry.version;
  $("downloadInfo").hidden = [
    "authors",
    "publishedBy",
    "totalDownloads",
    "versionDownloads",
  ].every((id) => $(id).hidden);
}
function features(keep = false) {
  const dep = current(),
    entry = versions.find((v) => v.version === $("version").value);
  versionInfo(dep, entry);
  if (!keep) $("defaults").checked = dep?.defaults ?? true;
  const included = $("defaults").checked ? entry?.defaults || [] : [];
  const choices = featureChoices(
    entry?.features || [],
    dep?.features || [],
    keep ? checked("features") : [],
    included,
  );
  for (const [id, group] of Object.entries(featureGroups(choices))) {
    $(id).replaceChildren(
      ...group.map((f) => box(f.name, f.checked, f.locked, f.source)),
    );
  }
  $("licenseLine").hidden = !entry?.license;
  $("bundle").hidden = !entry?.features.includes("default");
  $("featureSearch").hidden = !choices.length;
  if (!keep || $("featureSearch").hidden) $("filter").value = "";
  $("license").textContent = entry?.license || "";
  $("included").textContent = included.length
    ? "Includes " + included.join(", ")
    : "";
  controls();
}
function showSourceIcon(source) {
  $("gitIcon").hidden = !source.git;
  $("registryIcon").hidden = !!source.git || source.registry === false;
  $("localIcon").hidden = !!source.git || source.registry !== false;
}
function controls() {
  syncRowActions();
  const batch = $("updateAll");
  if (batch) batch.disabled = !!busy || !!data.cooldown;
  if (!selection) return;
  const dep = current(),
    version = $("version").value;
  const unavailable = !!pendingDetails || !versions.length;
  $("version").disabled = unavailable;
  $("editInstalled").disabled = unavailable;
  showSourceIcon(dep ?? selection.refs?.[0] ?? selection);
  $("kind").hidden = atRoot();
  $("removeLabel").textContent = atRoot() ? "Remove from workspace" : "Remove";
  $("remove").hidden = !dep;
  $("featureCount").textContent =
    $("features").querySelectorAll("input:checked").length;
  filterFlags();
  const status = versionStatus(dep, selection, atRoot());
  $("resolvedVersion").textContent =
    atRoot() && dep?.version ? "Installed " + dep.version : "";
  $("installed").textContent = status.text;
  $("installed").classList.toggle("installedPill", status.installed);
  $("installed").classList.toggle("declaredPill", status.declared);
  if (atRoot()) {
    memberControls();
    const resolved = dep?.version && !dep.version.includes(",");
    const local = dep?.registry === false;
    $("origin").hidden =
      $("destinations").hidden =
      $("editInstalled").hidden =
        true;
    $("target").hidden = local || Boolean(dep && !resolved);
    $("primary").hidden = local || Boolean(dep && !resolved);
    $("primary").textContent = !dep
      ? "Add to workspace"
      : primaryAction(dep, version) === "Downgrade"
        ? "Downgrade"
        : "Update";
    $("primary").title = "";
    $("primary").disabled =
      unavailable || !!busy || !version || version === dep?.version;
    $("featureBox").disabled = unavailable || !!dep;
    $("featureBox").hidden = local || !versions.length;
    return;
  }
  const action = primaryAction(dep, version);
  const sharedUpdate = dep?.shared && version !== dep.version;
  const local = dep?.registry === false || selection.registry === false;
  const locked = !!busy || !checked("members").length;
  $("primary").textContent = action;
  $("primary").hidden = local;
  $("primary").disabled =
    unavailable ||
    locked ||
    !version ||
    !!dep?.target ||
    !hasChanges(dep, version, $("defaults").checked, checked("features"));
  const source = sourceBadge(data, $("scope").value, dep ? [dep] : []);
  $("origin").hidden = !source;
  $("origin").textContent =
    source === "Workspace" ? "Inherited from workspace" : source;
  $("destinations").hidden = !installChoices(data.hasWorkspace, dep, local);
  $("destinations").disabled = $("primary").disabled;
  $("primary").title = $("destinations").hidden
    ? ""
    : "Install directly in selected members";
  $("target").hidden = local;
  $("memberCount").textContent = checked("members").length;

  $("remove").disabled = locked || !!dep?.target;
  $("featureBox").hidden = local || !versions.length;
  $("featureBox").disabled = unavailable || !!sharedUpdate;
  const edit = $("editInstalled");
  edit.hidden = !canEditInstalled(dep, version, versions);
  if (!edit.hidden) {
    edit.title = "Edit features for installed version " + dep.version;
    edit.setAttribute("aria-label", edit.title);
  }
}
function memberControls() {
  syncRowActions();
  const count = memberChanges.size;
  const locked = busy === "preview" || busy === "apply";
  $("inheritors").inert = locked;
  $("reviewMembers").textContent = count
    ? "Review changes (" + count + ")"
    : "Review changes";
  $("reviewMembers").disabled = !!busy || !count;
  $("remove").disabled = !!busy || count > 0;
  $("remove").title = count
    ? "Review or reset member changes before removing this dependency"
    : "Review dependency removal";
  $("resetMembers").disabled = locked || !count;
  let total = current()?.inheritors.length || 0;
  for (const enabled of memberChanges.values()) total += enabled ? 1 : -1;
  $("memberCount").textContent = total;
}
function memberCard(name, dep) {
  const item = document.createElement("li"),
    button = document.createElement("button"),
    title = document.createElement("strong"),
    path = document.createElement("small"),
    state = document.createElement("span");
  const inherited = dep.inheritors.includes(name);
  const reason = Object.hasOwn(dep.protected ?? {}, name)
    ? dep.protected[name]
    : "";
  title.textContent = name;
  path.textContent = data.members[name];
  button.append(
    document.querySelector(".identity .crateIcon").cloneNode(true),
    title,
    path,
    state,
  );
  item.append(button);
  button.disabled = !!reason;
  button.title = reason
    ? reason + " · " + path.textContent
    : "Toggle inheritance for " + name;
  function paint(enabled) {
    button.setAttribute("aria-pressed", String(enabled));
    const change = enabled === inherited ? "" : enabled ? "Add" : "Remove";
    button.dataset.change = change;
    state.textContent = reason || change || (enabled ? "✓" : "");
  }
  paint(inherited);
  button.onclick = () => {
    if (button.disabled) return;
    const enabled = !(memberChanges.get(name) ?? inherited);
    if (enabled === inherited) memberChanges.delete(name);
    else memberChanges.set(name, enabled);
    paint(enabled);
    memberControls();
  };
  return item;
}
function renderMembership(dep) {
  memberChanges.clear();
  const names = dep ? Object.keys(data.members) : [];
  $("inheritors").replaceChildren(
    ...names.map((name) => memberCard(name, dep)),
  );
  memberControls();
}
$("resetMembers").onclick = () => renderMembership(current());
$("reviewMembers").onclick = () => {
  const dep = current();
  if (!atRoot() || !dep || !memberChanges.size || busy) return;
  warning = "";
  enqueue(
    "preview",
    {
      action: "membership",
      name: selection.name,
      key: dep.key,
      changes: Object.fromEntries(memberChanges),
    },
    true,
  );
};
function members() {
  const scope = $("scope").value;
  $("tabMembers").hidden = !data.hasWorkspace || Boolean(scope);
  if (atRoot()) {
    const dep = current();
    $("tabMembers").hidden = !dep;
    $("memberHint").hidden = true;
    $("members").replaceChildren();
    renderMembership(dep);
    features();
    showTab(current()?.registry === false ? $("tabInfo") : $("tabFeatures"));
    return;
  }
  $("inheritors").replaceChildren();
  $("memberHint").hidden = false;
  $("memberHint").textContent = "Select the workspace members to change.";
  const refs = selection.refs?.filter((d) => d.kind === $("kind").value) || [];
  const names = refs.length
    ? [...new Set(refs.map((d) => d.member))]
    : scope
      ? [scope]
      : Object.keys(data.members);
  const first =
    refs.find((d) =>
      checkedRows(updates).some(
        (u) => u.name === d.name && u.member === d.member && u.kind === d.kind,
      ),
    ) || refs[0];
  $("members").replaceChildren(
    ...names.map((name) => {
      const ref = refs.find((d) => d.member === name);
      return box(
        name,
        names.length === 1 || name === first?.member,
        false,
        ref
          ? [
              ref.shared ? "Workspace" : "Direct",
              "Requires " + ref.req,
              ref.version ? "Installed " + ref.version : "Unresolved",
            ]
              .filter(Boolean)
              .join(" · ")
          : "",
      );
    }),
  );
  features();
  showTab(
    !checked("members").length
      ? $("tabMembers")
      : first?.registry === false ||
          selection.registry === false ||
          selection.parents
        ? $("tabInfo")
        : $("tabFeatures"),
  );
}
