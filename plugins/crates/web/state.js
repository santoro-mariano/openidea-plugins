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
// What the footer says once the change being previewed is applied.
let changeText = "",
  changeNote = "",
  droppedChoices = "",
  workspaceChange,
  applied,
  reselect;
// What the footer keeps, and the title of the last change that altered a file.
let lastChange = { text: "", unchanged: false, title: "" };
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
  syncFooter();
}
// The last change stands in for the idle status. Progress and errors show beside it.
function syncFooter() {
  $("status").hidden =
    $("lastChange").hidden === false &&
    !busy &&
    $("status").className !== "error";
}
function showChange(text, unchanged = false) {
  lastChange = { ...lastChange, text, unchanged };
  syncChange();
}
// The button follows the plugin: it compares the saved copy with the files.
function syncChange() {
  const { text, unchanged, title } = lastChange;
  const still = "You can still undo the last applied change.";
  let shown = text;
  if (unchanged)
    shown = !data.canUndo
      ? "Nothing changed"
      : "Nothing changed. " + (title ? "Last change: " + title : still);
  else if (!text && data.canUndo) shown = still;
  $("lastChange").hidden = !shown;
  $("lastText").textContent = shown;
  $("undo").hidden = !data.canUndo;
  syncFooter();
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
  reselect = undefined; // A later pick wins over the reload after a change.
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
