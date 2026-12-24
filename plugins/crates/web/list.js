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
    // Most members share a version, so each one is checked once.
    const installed = [...installedVersions({ refs: row.refs })];
    if (installed.some((version) => isBreaking(version, row.latest))) {
      badge.className = "new breaking";
      badge.title = "Breaking update available";
    }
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
    const breaking = isBreaking(dep.version, row.latest);
    const update = shortcut(
      false,
      "Update " +
        name +
        " to " +
        row.latest +
        (breaking ? ", a breaking version. Review first." : ""),
      breaking ? "new breaking" : "new",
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
