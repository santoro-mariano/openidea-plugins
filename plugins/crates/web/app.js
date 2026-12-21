let data = { members: {}, deps: [], workspaceDeps: [], transitive: [] },
  results = [],
  updates = [];
let searchTimer,
  activeSearch,
  resultsQuery,
  searchError = "";
const detailCache = new Map();
let activeDetails,
  pendingDetails,
  detailError = "";
const queryText = () => $("query").value.trim();
let selection,
  versions = [],
  review,
  busy = "",
  tasks = [],
  warning = "";
const collapsed = new Set(["Transitive"]);
const memberChanges = new Map();
const checked = (id) =>
  Array.from(
    $(id).querySelectorAll("input:checked:not(:disabled)"),
    (c) => c.value,
  );

function atRoot() {
  return $("scope").value === WORKSPACE;
}
function statusLine(text, failed = false) {
  $("status").textContent = text;
  $("status").className = failed ? "error" : "muted";
}
let dateTimer,
  checkingName,
  nextCheck = 0;
function checkedRows(rows) {
  return rows.filter((row) => !row.checkDate);
}
function pendingResult() {
  if (resultsQuery !== queryText()) return;
  const terms = searchFilter(resultsQuery).query.split(" ");
  return results.find(
    (row) =>
      row.checkDate && terms.every((t) => row.name.toLowerCase().includes(t)),
  );
}
function checkDates() {
  if (
    checkingName ||
    busy ||
    tasks.length ||
    review ||
    searchTimer !== undefined
  )
    return;
  const hit = pendingResult(),
    update =
      updates.find((row) => row.checkDate) ||
      updates.find((row) => row.installedAt === undefined);
  const row = (queryText() && hit) || update || hit;
  if (!row) return;
  checkingName = row.name;
  nextCheck = Date.now() + 1100;
  const current = updates
    .filter((u) => u.name === row.name)
    .map((u) => u.version);
  request("eligible", { name: row.name, current });
}
function scheduleDates() {
  if (
    !(
      pendingResult() ||
      updates.some((row) => row.checkDate || row.installedAt === undefined)
    )
  )
    return;
  clearTimeout(dateTimer);
  dateTimer = setTimeout(checkDates, Math.max(100, nextCheck - Date.now()));
}
function resolveDate({ name, version, stable, newerThan, dates = {} }) {
  results = results.flatMap((row) => {
    if (!row.checkDate || row.name !== name) return [row];
    return version ? [{ ...row, version, checkDate: false }] : [];
  });
  updates = updates.flatMap((row) => {
    if (row.name !== name) return [row];
    const installedAt = dates[row.version] ?? null;
    if (!row.checkDate) return [{ ...row, installedAt }];
    return stable && newerThan.includes(row.version)
      ? [{ ...row, latest: stable, checkDate: false, installedAt }]
      : [];
  });
  list();
}
function enqueue(op, fields = {}, first = false) {
  tasks = tasks.filter((t) => t.op !== op);
  tasks[first ? "unshift" : "push"]({ op, fields });
  pump();
}
function pump() {
  if (busy || checkingName || review) return;
  const next = tasks.shift();
  if (next) {
    if (next.op === "search") {
      activeSearch = next.fields.query;
      activeCursor = next.fields.cursor;
      next.fields = searchFilter(activeSearch);
      if (activeCursor) next.fields.cursor = activeCursor;
      if (next.fields.pending) return pump();
    }
    if (next.op === "details") activeDetails = next.fields;
    request(next.op, next.fields);
  } else if (detailError || warning) statusLine(detailError || warning, true);
  else if (atRoot() && data.workspaceDeps)
    statusLine(
      data.workspaceDeps.length +
        " workspace declarations · [workspace.dependencies]",
    );
  else
    statusLine(
      data.resolved
        ? data.deps.filter(
            (d) => !$("scope").value || d.member === $("scope").value,
          ).length +
            " direct declarations · " +
            checkedRows(updates).filter(
              (d) => !$("scope").value || d.member === $("scope").value,
            ).length +
            " with updates"
        : "Showing manifest requirements. The local dependency graph is unavailable.",
    );
}
function reset() {
  if (activeVersion >= 0) versionList.hidePopover();
  tasks = tasks.filter((task) => task.op !== "details");
  pendingDetails = undefined;
  detailError = "";
  memberChanges.clear();
  selection = null;
  versions = [];
  $("details").hidden = $("diff").hidden = true;
  $("empty").hidden = false;
}
function refresh() {
  cancelSearch();
  reset();
  tasks = [];
  warning = "";
  updates = [];
  results = [];
  resultsQuery = undefined;
  searchError = "";
  enqueue("workspace");
}
function rowActionsLocked() {
  return !!busy || memberChanges.size > 0;
}
function syncRowActions() {
  for (const button of $("list").querySelectorAll(".rowAction"))
    button.disabled = rowActionsLocked();
}
function dependencyRow(item, row, metadata) {
  const root = atRoot();
  const dep = row.refs?.length === 1 && row.refs[0];
  const actionable =
    dep && (root || (!dep.target && ($("scope").value || !data.hasWorkspace)));
  const canUpdate =
    actionable &&
    row.latest &&
    dep.registry &&
    (root || dep.shared || dep.key === dep.name);
  if (!canUpdate) item.append(...metadata);
  if (row.latest && !canUpdate) {
    const badge = document.createElement("span");
    badge.className = "new";
    badge.textContent = "↑ " + row.latest;
    badge.title = "Update available";
    item.append(badge);
  }
  if (!actionable) return item;
  const line = document.createElement("div");
  line.className = "dependencyRow";
  line.append(item);
  function shortcut(remove, label, style) {
    const button = document.createElement("button");
    button.className = "rowAction " + style;
    button.title = label;
    button.setAttribute("aria-label", label);
    button.disabled = rowActionsLocked();
    button.onclick = () => {
      if (rowActionsLocked()) return;
      previewDependency(row, dep, remove, {
        destination: root ? "root" : "member",
        kind: root ? "normal" : dep.kind,
        members: root ? [] : [dep.member],
        version: row.latest,
        defaults: dep.defaults,
        features: remove ? [] : dep.features,
      });
    };
    line.append(button);
    return button;
  }
  const name = row.key || row.name;
  if (canUpdate) {
    const update = shortcut(
      false,
      "Update " + name + " to " + row.latest,
      "new",
    );
    update.textContent = "↑ " + row.latest;
    line.append(...metadata);
    item.setAttribute(
      "aria-label",
      [name, ...metadata.map((element) => element.textContent)].join(", "),
    );
  }
  const from = root ? "workspace" : dep.member;
  const remove = shortcut(
    true,
    "Remove " + name + " from " + from,
    "rowRemove",
  );
  remove.append(document.querySelector("#remove svg").cloneNode(true));
  return line;
}
function group(label, rows, empty, specs) {
  const box = document.createElement("details"),
    title = document.createElement("summary");
  const heading = document.createElement("span");
  heading.append(label);
  if (label !== "Available") {
    const count = document.createElement("small");
    count.textContent = rows.length;
    heading.append(count);
  }
  title.append(heading);
  if (specs?.length) {
    const button = document.createElement("button");
    button.id = "updateAll";
    button.textContent = "Update all";
    button.title = data.cooldown
      ? "Update all cannot enforce the release cooldown"
      : "Preview compatible lockfile updates for visible crates";
    button.disabled = !!busy || !!data.cooldown;
    button.onclick = (event) => {
      event.preventDefault();
      warning = "";
      enqueue(
        "preview",
        { action: "updateAll", scope: $("scope").value, specs },
        true,
      );
    };
    title.append(button);
  }
  box.append(title);
  box.open = !collapsed.has(label);
  box.ontoggle = () => {
    if (!box.isConnected) return;
    if (box.open) collapsed.delete(label);
    else collapsed.add(label);
    scheduleAvailable();
  };
  const body =
    label === "Available" && rows.length > 25
      ? document.createElement("div")
      : null;
  if (label === "Available") availableView = { box, rows, body };
  if (body) {
    body.className = "availableWindow";
    body.style = "--rows: " + rows.length;
    box.append(body);
  } else {
    for (const row of rows) box.append(crateItem(row));
  }
  if (!rows.length) {
    const hint = document.createElement("div");
    hint.className = "note";
    hint.textContent = empty;
    box.append(hint);
  }
  return box;
}
function installedVersions(row) {
  const refs = row?.refs ?? (row?.parents ? [row] : []);
  return new Set(
    refs.flatMap((r) => r.version?.split(", ") || []).filter(Boolean),
  );
}
function vulnerabilities(row) {
  if (!data.audit) return [];
  const refs = row.refs ?? (row.parents ? [row] : []);
  const versions = installedVersions({
    refs: refs.filter((r) => r.registry && !r.git),
  });
  return Array.from(versions).flatMap((v) =>
    (data.audit[row.name + "@" + v] || []).map(
      (finding) => v + " · " + finding,
    ),
  );
}
function crateItem(row) {
  const item = document.createElement("button");
  const name = document.createElement("strong"),
    version = document.createElement("small");
  name.textContent = row.key || row.name;
  const installed = installedVersions(row);
  version.textContent = installed.size
    ? [...installed].join(", ")
    : row.refs
      ? [...new Set(row.refs.map((r) => r.req))].join(", ")
      : row.version || "";
  if (row.oldest !== undefined)
    version.title =
      "Installed release published " +
      new Date(row.oldest).toISOString().slice(0, 10);
  item.className = "item";
  item.dataset.name = row.name;
  item.title = row.description || row.name;
  const findings = vulnerabilities(row);
  if (findings.length) {
    const alert = document.createElement("span");
    alert.className = "advisory";
    alert.textContent = "!";
    alert.setAttribute("aria-hidden", "true");
    const warning =
      "Known vulnerabilities in installed releases\n" + findings.join("\n");
    item.title += "\n" + warning;
    item.setAttribute("aria-description", warning);
    item.append(alert);
  }
  item.append(name);
  const metadata = [];
  const sourceText = sourceBadge(data, $("scope").value, row.refs);
  if (sourceText) {
    const source = document.createElement("span");
    source.className = "source";
    source.textContent = sourceText;
    metadata.push(source);
  }
  metadata.push(version);
  item.setAttribute(
    "aria-pressed",
    String(
      selection?.name === row.name &&
        selection?.version === row.version &&
        selection?.key === row.key,
    ),
  );
  item.onclick = () => choose(row);
  return dependencyRow(item, row, metadata);
}
function visibleRange(count, offset, height, rowHeight) {
  const start = Math.max(0, Math.floor(offset / rowHeight) - 6);
  const end = Math.min(count, Math.ceil((offset + height) / rowHeight) + 6);
  return [start, end];
}

function renderWindow(body, rows, viewport) {
  const rect = body.getBoundingClientRect();
  if (!rect.height) return;
  const [start, end] = visibleRange(
    rows.length,
    viewport.top - rect.top,
    viewport.height,
    rect.height / rows.length,
  );
  for (const node of Array.from(body.children)) {
    const i = Number(node.dataset.index);
    if ((i < start || i >= end) && node !== document.activeElement)
      node.remove();
  }
  let node = body.firstElementChild;
  if (node && Number(node.dataset.index) < start)
    node = node.nextElementSibling;
  for (let i = start; i < end; i++) {
    if (node && Number(node.dataset.index) === i) {
      node = node.nextElementSibling;
      continue;
    }
    const item = crateItem(rows[i]);
    item.dataset.index = i;
    item.style.top = (100 * i) / rows.length + "%";
    body.insertBefore(item, node);
  }
}

function loadMore() {
  if (
    !nextCursor ||
    busy ||
    review ||
    tasks.length ||
    resultsQuery !== queryText()
  )
    return;
  searchError = "";
  enqueue("search", { query: resultsQuery, cursor: nextCursor });
}

function updateAvailable() {
  if (!availableView?.box.open || !$("list").clientHeight) return;
  const { box, rows, body } = availableView;
  const viewport = $("list").getBoundingClientRect();
  if (body) renderWindow(body, rows, viewport);
  if (
    pendingResult() ||
    !nextCursor ||
    searchError ||
    emptyPages >= emptyPageLimit
  )
    return;
  const bottom = box.getBoundingClientRect().bottom;
  if (bottom >= viewport.top && bottom <= viewport.bottom + 120) loadMore();
}

const emptyPageLimit = 3;
let availableView,
  frame,
  nextCursor,
  activeCursor,
  emptyPages = 0;
function scheduleAvailable() {
  if (!frame && window.requestAnimationFrame)
    frame = window.requestAnimationFrame(() => {
      frame = undefined;
      updateAvailable();
    });
}
$("list").onscroll = scheduleAvailable;
if (window.ResizeObserver)
  new ResizeObserver(scheduleAvailable).observe($("list"));

function syncPageSkeleton() {
  if (!availableView) return;
  const { box } = availableView;
  const loading =
    busy === "search" &&
    !!activeCursor &&
    activeCursor === nextCursor &&
    activeSearch === queryText() &&
    !searchError;
  box.setAttribute("aria-busy", String(loading));
  if (loading && !availableView.skeleton) {
    const skeleton = document.createElement("div");
    skeleton.className = "pageSkeleton";
    skeleton.setAttribute("aria-hidden", "true");
    for (let i = 0; i < 3; i++) skeleton.append(document.createElement("div"));
    box.append(skeleton);
    availableView.skeleton = skeleton;
  }
  if (availableView.skeleton) availableView.skeleton.hidden = !loading;
}

function availableGroup(rows) {
  const query = queryText();
  const criteria = searchFilter(query);
  let hint = "No crates found.";
  if (criteria.pending)
    hint = "Enter a " + criteria.pending + " after the colon.";
  else if (searchError) hint = searchError;
  else if (resultsQuery !== query) hint = "Searching crates.io…";
  else if (pendingResult()) hint = "Checking release dates…";
  else if (nextCursor)
    hint =
      emptyPages >= emptyPageLimit ? "No matches yet." : "Searching crates.io…";
  else if (data.cooldown && !results.length)
    hint = "No matching releases within the cutoff.";
  else if (results.length) hint = "No additional matches.";
  else if (query) hint = "No results for “" + query + "” on crates.io.";
  const box = group("Available", rows, hint);
  if (searchError && rows.length) {
    const note = document.createElement("div");
    note.className = "note";
    note.textContent = searchError;
    box.append(note);
  }
  if (searchError || (nextCursor && emptyPages >= emptyPageLimit)) {
    const retry = document.createElement("button");
    retry.textContent = searchError ? "Retry search" : "Load more";
    retry.className = "retrySearch";
    retry.onclick = nextCursor
      ? () => {
          emptyPages = 0;
          loadMore();
        }
      : searchCrates;
    box.append(retry);
  }
  syncPageSkeleton();
  return box;
}
function list(appending = false) {
  const groups = catalog(
    data,
    resultsQuery === queryText() ? checkedRows(results) : [],
    checkedRows(updates),
    $("scope").value,
    $("query").value,
  );
  if (appending) {
    emptyPages =
      groups.available.length > availableView.rows.length ? 0 : emptyPages + 1;
  }
  const top = $("list").scrollTop;
  const focused =
    appending &&
    document.activeElement &&
    availableView.box.contains(document.activeElement)
      ? document.activeElement.dataset.name
      : undefined;
  $("list").replaceChildren(
    group(
      atRoot() ? "Workspace dependencies" : "Installed",
      groups.installed,
      "No matching dependencies",
      groups.updateSpecs,
    ),
    availableGroup(groups.available),
    ...(atRoot()
      ? []
      : [
          group(
            "Transitive",
            groups.transitive,
            "No indirect dependencies found",
          ),
        ]),
  );
  $("list").scrollTop = top;
  if (availableView.body && availableView.box.open)
    renderWindow(
      availableView.body,
      availableView.rows,
      $("list").getBoundingClientRect(),
    );
  if (focused) {
    const row = Array.from(availableView.box.querySelectorAll(".item")).find(
      (item) => item.dataset.name === focused,
    );
    row?.focus({ preventScroll: true });
  }
  scheduleAvailable();
}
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
    $("primary").textContent = dep ? "Update lockfile" : "Add to workspace";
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
function preferredVersion(row, dep) {
  return (
    row.latest ||
    dep?.version ||
    (atRoot() && dep?.req?.match(/^=?\d+\.\d+\.\d+$/)
      ? dep.req.replace(/^=/, "")
      : row.version)
  );
}
const versionButton = $("version");
const versionList = $("versionList");
let activeVersion = -1;
let versionPrefix = "",
  lastVersionKey = 0;

function versionLabel(node, version, publishedAt) {
  const number = document.createElement("span");
  number.textContent = version;
  node.replaceChildren(number);
  const time = Date.parse(publishedAt);
  if (Number.isFinite(time)) {
    const date = document.createElement("span");
    date.className = "versionDate";
    date.textContent = "(" + new Date(time).toISOString().slice(0, 10) + ")";
    node.append(date);
  }
  node.title = version;
}

function setVersion(value) {
  versionButton.value = value;
  const entry = versions.find((v) => v.version === value);
  versionLabel(versionButton, value, entry?.publishedAt);
  versions.forEach((v, i) => {
    versionList.children[i].setAttribute(
      "aria-selected",
      String(v.version === value),
    );
  });
}

function showVersions(info, preferred) {
  const installed = installedVersions(selection);
  versions = info.versions.filter(
    (v) => !v.excluded || installed.has(v.version),
  );
  versionList.replaceChildren(
    ...versions.map(({ version, publishedAt }, i) => {
      const option = document.createElement("div");
      option.id = "version-" + i;
      option.setAttribute("role", "option");
      versionLabel(option, version, publishedAt);
      option.onclick = () => {
        versionList.hidePopover();
        versionButton.focus({ preventScroll: true });
        if (version !== versionButton.value) {
          setVersion(version);
          features(true);
        }
      };
      return option;
    }),
  );
  const previous = versionButton.value;
  setVersion(
    versions.find((v) => v.version === preferred)?.version ??
      versions.find((v) => v.version === previous)?.version ??
      versions[0]?.version ??
      "",
  );
}

function highlightVersion(index) {
  const old = versionList.children[activeVersion];
  if (old) delete old.dataset.active;
  activeVersion = index;
  const option = versionList.children[index];
  if (!option) {
    versionButton.removeAttribute("aria-activedescendant");
    return;
  }
  option.dataset.active = "true";
  versionButton.setAttribute("aria-activedescendant", option.id);
  option.scrollIntoView({ block: "nearest" });
}

function placeVersions() {
  const rect = versionButton.getBoundingClientRect();
  const below = innerHeight - rect.bottom - 8;
  const above = rect.top - 8;
  const up =
    below < Math.min(220, versionList.scrollHeight + 2) && above > below;
  versionList.style.minWidth = rect.width + "px";
  versionList.style.maxHeight =
    Math.min(280, Math.max(0, up ? above : below)) + "px";
  versionList.style.left =
    Math.max(4, rect.right - versionList.offsetWidth) + "px";
  versionList.style.top =
    (up ? rect.top - versionList.offsetHeight - 4 : rect.bottom + 4) + "px";
}

versionList.onbeforetoggle = (event) => {
  const open = event.newState === "open";
  versionButton.setAttribute("aria-expanded", String(open));
  if (open)
    activeVersion = versions.findIndex(
      (v) => v.version === versionButton.value,
    );
  else {
    versionPrefix = "";
    highlightVersion(-1);
  }
};
versionList.ontoggle = (event) => {
  if (event.newState !== "open") return;
  placeVersions();
  highlightVersion(activeVersion);
};
window.addEventListener?.("resize", () => {
  if (activeVersion >= 0) placeVersions();
});
versionButton.onkeydown = (event) => {
  const key = event.key;
  if (event.isComposing || versionButton.disabled) return;
  if (
    !event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    /^[a-z0-9.+-]$/i.test(key)
  ) {
    event.preventDefault();
    if (event.timeStamp - lastVersionKey > 800) versionPrefix = "";
    lastVersionKey = event.timeStamp;
    versionPrefix += key.toLowerCase();
    const match = versions.findIndex((v) =>
      v.version.toLowerCase().startsWith(versionPrefix),
    );
    if (match >= 0) {
      if (activeVersion < 0) versionList.showPopover();
      highlightVersion(match);
    } else versionPrefix = "";
    return;
  }
  versionPrefix = "";
  if (key === "Escape" || key === "Tab") {
    if (activeVersion >= 0) {
      if (key === "Escape") event.preventDefault();
      versionList.hidePopover();
    }
    return;
  }
  if (key === "Enter" || key === " ") {
    if (activeVersion < 0) return;
    event.preventDefault();
    versionList.children[activeVersion].click();
    return;
  }
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(key)) return;
  event.preventDefault();
  if (activeVersion < 0) versionList.showPopover();
  const last = versions.length - 1;
  const next = {
    ArrowDown: Math.min(last, activeVersion + 1),
    ArrowUp: Math.max(0, activeVersion - 1),
    Home: 0,
    End: last,
  };
  highlightVersion(next[key]);
};

function choose(row) {
  reset();
  selection = row;
  const dep =
    row.refs?.find((d) =>
      checkedRows(updates).some(
        (u) =>
          u.name === row.name && u.member === d.member && u.kind === d.kind,
      ),
    ) || row.refs?.[0];
  $("empty").hidden = true;
  $("details").hidden = false;
  $("name").textContent = row.name;
  const registry = dep?.registry !== false && row.registry !== false;
  const cached = registry && detailCache.get(row.name);
  if (registry) pendingDetails = { name: row.name, versionsOnly: !!cached };
  metadata(cached || row);
  $("kind").value = dep?.kind || "normal";
  versionList.replaceChildren();
  versionButton.value = "";
  const preferred = preferredVersion(row, dep);
  if (cached) showVersions(cached, preferred);
  else
    setVersion(
      data.cooldown ? dep?.version || row.version || "" : preferred || "",
    );
  members();
  list();
  if (pendingDetails) enqueue("details", pendingDetails, true);
}
function preview(remove, destination = "member") {
  if (!remove && $("primary").disabled) return;
  if (remove && (!current() || busy || (atRoot() && memberChanges.size)))
    return;
  previewDependency(selection, current(), remove, {
    destination: atRoot() ? "root" : destination,
    kind: $("kind").value,
    members: checked("members"),
    version: $("version").value,
    features: checked("features"),
    defaults: $("defaults").checked,
  });
}
function previewDependency(row, dep, remove, fields) {
  const version = fields.version;
  const changing = dep && version !== dep.version;
  const action = remove
    ? "remove"
    : changing
      ? dep.shared
        ? "update"
        : "upgrade"
      : "add";
  enqueue(
    "preview",
    {
      ...fields,
      name: row.name,
      action,
      key: row.key,
      version: remove || (dep && !changing) ? "" : version,
    },
    true,
  );
}
function report(msg) {
  if (msg.busy === "eligible") {
    statusLine("Checking release dates for " + checkingName + "…");
    return;
  }
  if (msg.busy) {
    busy = msg.busy;
    if (activeCursor) syncPageSkeleton();
    statusLine(
      {
        workspace: "Reading workspace",
        updates: "Checking for updates",
        search: activeCursor ? "Loading more crates" : "Searching crates.io",
        details: activeDetails?.versionsOnly
          ? "Refreshing versions"
          : "Loading versions and features",
        preview: "Previewing changes",
        apply: "Applying changes",
        cancel: "Canceling",
      }[busy] + "…",
    );
    controls();
  }
  if (msg.members) {
    if (msg.cooldown !== data.cooldown) detailCache.clear();
    data = msg;
    const audit = $("auditStatus");
    audit.textContent = data.audit
      ? "RustSec · local"
      : "RustSec · unavailable";
    audit.title = data.audit
      ? "Checked Cargo.lock against the local advisory database. Results depend on its age and audit configuration."
      : "Requires Cargo.lock, cargo-audit and a local RustSec database on the project host.";
    $("cooldown").textContent = data.cooldown || "";
    $("cooldown").hidden = !data.cooldown;
    $("scope").hidden = !data.hasWorkspace;
    options($("scope"), [
      ...(data.hasWorkspace ? [[WORKSPACE, "Workspace"]] : []),
      ["", "All members"],
      ...Object.keys(data.members).map((n) => [n, n]),
    ]);
    if (!data.hasWorkspace) $("scope").value = "";
    list();
    enqueue("updates");
    if (searchTimer === undefined && !tasks.some((t) => t.op === "search"))
      enqueue("search", { query: queryText() });
  }
  if (msg.eligible) resolveDate(msg.eligible);
  if (msg.updates) {
    updates = msg.updates;
    list();
    if (selection?.refs) {
      const row = catalog(
        data,
        [],
        checkedRows(updates),
        $("scope").value,
        "",
      ).installed.find((r) => r.key === selection.key);
      if (row?.latest && !selection.latest && !memberChanges.size) {
        if (pendingDetails) selection = row;
        else choose(row);
      }
    }
  }
  if (msg.results && activeSearch === queryText()) {
    resultsQuery = activeSearch;
    searchError = "";
    if (activeCursor) {
      const seen = new Set(results.map((row) => row.name));
      for (const row of msg.results) {
        if (!seen.has(row.name)) results.push(row);
        seen.add(row.name);
      }
    } else {
      results = msg.results;
      emptyPages = 0;
    }
    nextCursor = msg.nextCursor;
    list(!!activeCursor);
  }
  if (
    msg.details &&
    activeDetails &&
    activeDetails === pendingDetails &&
    msg.details.name === activeDetails.name
  ) {
    const { name, versionsOnly } = activeDetails;
    const info = versionsOnly
      ? { ...detailCache.get(name), versions: msg.details.versions }
      : msg.details;
    detailCache.delete(name);
    detailCache.set(name, info);
    if (detailCache.size > 50)
      detailCache.delete(detailCache.keys().next().value);
    pendingDetails = undefined;
    if (!versionsOnly) metadata(info);
    showVersions(info, preferredVersion(selection, current()));
    features(versionsOnly);
  }
  if (msg.preview) {
    review = msg;
    statusLine("Waiting for confirmation…");
    openidea.postMessage("review:open");
  }
  if (msg.diff) {
    updates = [];
    reset();
    $("empty").hidden = true;
    $("diff").hidden = false;
    $("diff").textContent = msg.diff;
    tasks = [];
    enqueue("workspace");
  }
  if (msg.error && checkingName) {
    resolveDate({ name: checkingName });
    warning =
      "Could not verify release dates for " +
      checkingName +
      ". Refresh to retry. " +
      msg.error;
    nextCheck = Date.now() + 60000;
  } else if (msg.error && busy === "details") {
    if (activeDetails && activeDetails === pendingDetails) {
      detailError =
        (activeDetails.versionsOnly ? "Showing cached details. " : "") +
        msg.error +
        " Select the crate again to retry.";
      statusLine(detailError, true);
    }
  } else if (msg.error && busy === "search") {
    if (activeSearch === queryText()) {
      if (!activeCursor) resultsQuery = undefined;
      searchError = "Search failed. " + msg.error;
      list();
    }
  } else if (msg.error) {
    warning = msg.error;
    statusLine(warning, true);
  }
  if (msg.done) {
    checkingName = undefined;
    activeDetails = undefined;
    activeCursor = undefined;
    busy = "";
    if (availableView?.skeleton) syncPageSkeleton();
    controls();
    pump();
    scheduleDates();
    scheduleAvailable();
  }
}
function cancelSearch() {
  activeSearch = undefined;
  nextCursor = undefined;
  if (availableView?.skeleton) syncPageSkeleton();
  emptyPages = 0;
  clearTimeout(searchTimer);
  searchTimer = undefined;
  tasks = tasks.filter((task) => task.op !== "search");
}
function searchCrates() {
  const query = queryText();
  if (busy === "search" && activeSearch === query) return;
  cancelSearch();
  warning = "";
  if (searchError || collapsed.has("Available")) {
    searchError = "";
    collapsed.delete("Available");
    list();
  }
  enqueue("search", { query }, true);
}
function scheduleSearch(event) {
  cancelSearch();
  reset();
  searchError = "";
  collapsed.delete("Available");
  $("list").scrollTop = 0;
  list();
  if (!event.isComposing) searchTimer = setTimeout(searchCrates, 350);
}
$("query").oninput = scheduleSearch;
$("query").addEventListener("compositionend", scheduleSearch);
$("query").onkeydown = (event) => {
  if (event.key !== "Enter" || event.isComposing) return;
  submitSearch();
};
function submitSearch() {
  reset();
  $("list").scrollTop = 0;
  list();
  searchCrates();
}
$("scope").onchange = () => {
  reset();
  list();
  if (!busy) pump();
};
$("kind").onchange = members;
$("members").onchange = () => features(!selection.refs);
$("editInstalled").onclick = () => {
  const query = $("filter").value;
  setVersion(current().version);
  features();
  $("featureList").scrollTop = 0;
  if ($("featureSearch").hidden) {
    $("tabFeatures").focus();
  } else {
    $("filter").value = query;
    filterFlags();
    $("filter").focus();
  }
};
$("defaults").onchange = () => features(true);
$("filter").oninput = () => {
  $("featureList").scrollTop = 0;
  filterFlags();
};
$("features").onchange = ({ target }) => {
  const focused = document.activeElement === target;
  features(true);
  if (focused)
    Array.from($("features").querySelectorAll("input"))
      .find((input) => input.value === target.value)
      ?.focus({ preventScroll: true });
};
$("refresh").onclick = refresh;
const menu = $("installMenu");
function placeInstallMenu() {
  const button = $("destinations").getBoundingClientRect();
  menu.style.left = Math.max(4, button.right - menu.offsetWidth) + "px";
  menu.style.top =
    Math.max(
      4,
      Math.min(button.bottom + 4, innerHeight - menu.offsetHeight - 4),
    ) + "px";
}
menu.ontoggle = (event) => {
  if (event.newState !== "open") return;
  const names = checked("members").join(", ");
  $("directHint").textContent = "Pin " + $("version").value + " in " + names;
  const shared = data.workspaceVersions;
  $("workspaceHint").textContent = Object.hasOwn(shared, selection.name)
    ? "Use existing requirement " +
      (shared[selection.name] || "(custom source)") +
      " in " +
      names
    : "Share " + $("version").value + " at the root and enable it in " + names;
  placeInstallMenu();
  $("directInstall").focus();
};
$("directInstall").onclick = () => {
  menu.hidePopover();
  preview(false);
};
$("workspaceInstall").onclick = () => {
  menu.hidePopover();
  preview(false, "workspace");
};
$("primary").onclick = () => preview(false);
$("remove").onclick = () => preview(true);
function reviewMessage(message) {
  if (!review) return;
  if (message === "review:ready") {
    openidea.postMessage("review:data:" + JSON.stringify(review));
    return;
  }
  const token = review.token;
  const apply = message === "review:apply:" + token;
  if (!apply && message !== "review:closed" && message !== "review:error")
    return;
  review = undefined;
  warning =
    message === "review:error"
      ? "Could not open the change review. Nothing was applied."
      : "";
  enqueue(apply ? "apply" : "cancel", apply ? { token } : {}, true);
}
if (window.openidea) {
  openidea.onMessage(reviewMessage);
  openidea.onMessage((message) => {
    if (message === "docs-error")
      statusLine("Could not open crate link.", true);
  });
  connectPanel(report);
  refresh();
}
