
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
  const dep = current();
  const defaults = $("defaults").checked;
  previewDependency(selection, dep, remove, {
    destination: atRoot() ? "root" : destination,
    kind: $("kind").value,
    members: checked("members"),
    version: $("version").value,
    features: checked("features"),
    // The other selected members may differ from the one shown.
    defaults: dep && dep.defaults === defaults ? undefined : defaults,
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
  // A version past an inherited requirement is the workspace's to change. The
  // plugin knows when that is; this is what to ask for then.
  workspaceChange =
    action === "update" && fields.destination === "member"
      ? {
          ...fields,
          name: row.name,
          action,
          key: dep.key,
          destination: "root",
          kind: "normal",
          members: [],
          features: [],
        }
      : undefined;
  // The workspace change carries no features, so the footer says what it drops.
  changeNote = "";
  const chosen =
    fields.features?.some((name) => !dep?.features?.includes(name)) ||
    (fields.defaults ?? dep?.defaults) !== dep?.defaults;
  droppedChoices = chosen
    ? "Feature choices were not applied. Choose them again."
    : "";
  changeText =
    row.name +
    (!dep ? " added" : changing ? " updated to " + version : " updated");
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
        undo: "Undoing the last change",
      }[busy] + "…",
    );
    controls();
  }
  if (msg.members) {
    if (msg.cooldown !== data.cooldown) detailCache.clear();
    data = msg;
    syncChange();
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
    if (reselect) {
      const { installed } = catalog(data, [], [], $("scope").value, "");
      const row = installed.find((entry) => entry.key === reselect);
      reselect = undefined;
      if (row) choose(row);
      else {
        reset();
        list();
      }
    }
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
  if (msg.sharedRequirement && workspaceChange) {
    enqueue("preview", workspaceChange, true);
    workspaceChange = undefined;
    changeNote = droppedChoices;
    return;
  }
  if (msg.preview) {
    applied = {
      quick: msg.quick === true,
      text: msg.quick === true ? changeText : "Changes applied",
      note: changeNote,
      title: (msg.title || "").replace(/\?$/, ""),
    };
    changeNote = "";
    if (applied.quick) enqueue("apply", { token: msg.token }, true);
    else {
      review = msg;
      statusLine("Waiting for confirmation…");
      openidea.postMessage("review:open");
    }
  }
  if (msg.diff && !msg.error && !msg.undone && applied) {
    if (msg.unchanged) showChange("", true);
    else {
      const { text, note, title } = applied;
      const parts = [text, msg.moves, note, msg.undo].filter(Boolean);
      const said = parts.map((part) => part.replace(/\.$/, "")).join(". ");
      data.canUndo = !msg.undo;
      lastChange.title = title;
      showChange(parts.length > 1 ? said + "." : said);
    }
  }
  if (msg.undone) {
    data.canUndo = false;
    lastChange.title = "";
    showChange("");
  }
  // A one-click change and Undo keep the list where it was. A failure shows its diff.
  if (msg.diff && !msg.error && (msg.undone || applied?.quick)) {
    reselect = selection && (selection.key || selection.name);
    if (!selection) {
      // What is left on screen describes an earlier change.
      $("diff").hidden = true;
      $("empty").hidden = false;
    }
    updates = [];
    tasks = [];
    enqueue("workspace");
  } else if (msg.diff) {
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
    changeNote = "";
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
$("undo").onclick = () => {
  warning = "";
  enqueue("undo", {}, true);
};
$("primary").onclick = () => preview(false);
$("remove").onclick = () => preview(true);
function reviewMessage(message) {
  if (!review) return;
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
