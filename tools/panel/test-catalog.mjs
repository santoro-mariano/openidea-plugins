import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { loadPanel, panelSource } from "./crates-page.mjs";

function model() {
  const code = readFileSync(
    new URL("../../plugins/crates/web/catalog.js", import.meta.url),
    "utf8",
  );
  return runInNewContext(
    code +
      "\n({catalog,featureChoices,primaryAction,hasChanges,featureGroups,canEditInstalled,versionStatus,installChoices,dependencySource,sourceBadge,isBreaking})",
  );
}
const dep = {
  name: "serde",
  member: "a",
  kind: "normal",
  version: "1.0.9",
  registry: true,
};
const data = {
  deps: [
    dep,
    { ...dep, member: "b" },
    { name: "local", member: "b", registry: false },
  ],
  transitive: [
    { name: "serde", version: "1.0.9" },
    { name: "log", version: "0.4.0", parent: "x", members: ["a"] },
    { name: "log", version: "0.4.0", parent: "y", members: ["b"] },
  ],
};
const results = [{ name: "serde" }, { name: "rand" }, { name: "log" }];
const updates = [{ ...dep, latest: "1.0.10" }];
test("one row per crate, updates on installed rows and direct dependencies first", () => {
  const groups = model().catalog(data, results, updates, "", "");
  assert.deepEqual(
    Array.from(groups.installed, (r) => r.name),
    ["serde", "local"],
  );
  assert.equal(groups.installed[0].refs.length, 2);
  assert.equal(groups.installed[0].latest, "1.0.10");
  assert.deepEqual(
    Array.from(groups.available, (r) => r.name),
    ["rand"],
  );
  assert.equal(groups.transitive[0].parents.join(","), "x,y");
});
test("scope and text filter apply to grouped results", () => {
  const groups = model().catalog(data, results, updates, "b", "");
  assert.equal(
    groups.installed.find((r) => r.name === "serde").latest,
    undefined,
  );
  assert.equal(groups.transitive[0].parents.join(","), "y");
  assert.equal(
    model().catalog(data, results, updates, "a", "SER").installed.length,
    1,
  );
});
test("features belong to the selected version and default has its own control", () => {
  const { featureChoices, primaryAction } = model();
  const choices = featureChoices(
    ["default", "serde", "log"],
    ["log"],
    ["removed", "serde"],
  );
  assert.equal(choices.map((f) => f.name).join(","), "log,serde");
  assert.equal(choices[0].locked, true);
  assert.equal(choices[1].checked, true);
  assert.equal(primaryAction(null, "1.0.1"), "Install");
  assert.equal(primaryAction(dep, "1.0.10"), "Update");
  assert.equal(primaryAction(dep, "1.0.9"), "Apply features");
  assert.equal(primaryAction(dep, "1.0.8"), "Downgrade");
});
test("default bundle shows included flags without pinning them", () => {
  const { featureChoices } = model();
  const flags = featureChoices(
    ["default", "std", "derive"],
    [],
    ["derive"],
    ["std"],
  );
  assert.equal(flags.find((f) => f.name === "std").locked, true);
  assert.equal(flags.find((f) => f.name === "std").checked, true);
  assert.equal(featureChoices(["std"], [], [], [])[0].locked, false);
});
test("feature rows identify manifest and default sources separately", () => {
  const flags = model().featureChoices(
    ["std", "rc", "derive"],
    ["rc"],
    ["derive"],
    ["rc", "std"],
  );
  assert.deepEqual(
    Array.from(flags, (f) => f.source),
    ["", "Manifest", "Default"],
  );
});
test("apply is available only for a feature or default change at the installed version", () => {
  const { hasChanges } = model();
  const installed = { ...dep, defaults: true };
  assert.equal(hasChanges(installed, dep.version, true, []), false);
  assert.equal(hasChanges(installed, dep.version, false, []), true);
  assert.equal(hasChanges(installed, dep.version, true, ["derive"]), true);
  assert.equal(hasChanges(installed, "2", true, []), true);
  assert.equal(hasChanges(null, "2", true, []), true);
});
test("crate actions and license stay in the header above the scrolling content", () => {
  const html = readFileSync(
    new URL("../../plugins/crates/web/index.html", import.meta.url),
    "utf8",
  );
  const header = html.split('class="identity"')[1].split('id="content"')[0];
  for (const id of [
    "installed",
    "target",
    "version",
    "kind",
    "primary",
    "remove",
    "license",
  ])
    assert.ok(header.includes('id="' + id + '"'), id);
  assert.match(header, /aria-label="License"/);
});
test("empty details show a decorative crate and selection guidance", () => {
  const html = readFileSync(new URL("../../plugins/crates/web/index.html", import.meta.url), "utf8");
  const empty = html.split('id="empty"')[1].split('id="details"')[0];
  assert.match(empty, /<svg[^>]*aria-hidden="true"/);
  assert.match(empty, /Select a crate/);
  assert.match(empty, /Choose a crate from the list to view versions, features, and details\./);
  assert.match(html, /id="version"[^>]*role="combobox"[^>]*aria-controls="versionList"/);
  assert.match(html, /id="versionList"[^>]*role="listbox"/);
});

test("only optional category pills follow the description before the tabs", () => {
  const web = new URL("../../plugins/crates/web/", import.meta.url);
  const html = readFileSync(new URL("index.html", web), "utf8");
  const app = panelSource();
  assert.match(
    html,
    /id="description"[^>]*><\/p>\s*<div id="categories" hidden><\/div>\s*<\/div>\s*<div id="headerBottom"/,
  );
  assert.doesNotMatch(app, /\$\("(hint|membershipHint)"\)/);
});
test("feature groups keep enabled, locked and available flags in name order", () => {
  const { featureChoices, featureGroups } = model();
  const flags = featureChoices(
    ["std", "alloc", "derive", "rc"],
    ["rc"],
    ["derive"],
    ["std"],
  );
  const groups = featureGroups(flags);
  assert.equal(groups.enabled.map((f) => f.name).join(","), "derive,rc,std");
  assert.equal(groups.available.map((f) => f.name).join(","), "alloc");
});
test("the version picker sits beside its action and removal stays separate", () => {
  const html = readFileSync(
    new URL("../../plugins/crates/web/index.html", import.meta.url),
    "utf8",
  );
  const actions = html.split('id="actions"')[1].split('id="headerBottom"')[0];
  assert.match(
    actions,
    /id="kind"[\s\S]*Regular dependency[\s\S]*Development dependency[\s\S]*Build dependency/,
  );
  assert.match(actions, /id="remove"/);
  assert.doesNotMatch(actions, /id="versionAction"/);
  const bottom = html.split('id="headerBottom"')[1].split('id="content"')[0];
  assert.match(
    bottom,
    /id="tabs"[\s\S]*id="versionAction"[\s\S]*Version<\/label>\s*<button\s+id="version"[\s\S]*id="primary"/,
  );
});
test("shared updates offer a shortcut only when the installed version is selectable", () => {
  const { canEditInstalled } = model();
  const ref = { ...dep, shared: true };
  const versions = [{ version: dep.version }, { version: "2.0.0" }];
  assert.ok(canEditInstalled(ref, "2.0.0", versions));
  assert.ok(!canEditInstalled(ref, dep.version, versions));
  assert.ok(!canEditInstalled(ref, "2.0.0", []));
  assert.ok(!canEditInstalled(dep, "2.0.0", versions));
});
test("downloads sit between the crate name and the Declared or Installed pill", () => {
  const html = readFileSync(new URL("../../plugins/crates/web/index.html", import.meta.url), "utf8");
  const headerIds = [...html.matchAll(/id="([^"]+)"/g)].map((match) => match[1]);
  const start = headerIds.indexOf("name");
  assert.deepEqual(headerIds.slice(start, start + 5), [
    "name", "downloadLine", "downloadCount", "resolvedVersion", "installed",
  ]);
});
test("the installed version and license are adjacent without a status dot", () => {
  const web = new URL("../../plugins/crates/web/", import.meta.url);
  assert.match(
    readFileSync(new URL("index.html", web), "utf8"),
    /id="installed"><\/span>\s*<small id="licenseLine"/,
  );
  assert.doesNotMatch(
    readFileSync(new URL("catalog.css", web), "utf8"),
    /#installed::before/,
  );
});
test("only resolved direct dependencies get the installed version pill", () => {
  const { versionStatus } = model();
  assert.equal(versionStatus(dep, {}).installed, true);
  assert.equal(versionStatus(dep, {}).text, "Installed 1.0.9");
  const unresolved = versionStatus({ ...dep, version: "", req: "^1" }, {});
  assert.equal(unresolved.installed, false);
  assert.equal(unresolved.text, "Requires ^1");
  const indirect = versionStatus(null, { parents: ["x"], version: "2" });
  assert.equal(indirect.installed, false);
  assert.equal(indirect.text, "Transitive 2");
  assert.equal(versionStatus(null, results[1]).installed, false);
});

test("member scope hides Members and keyboard navigation skips it until All members is restored", () => {
  const fields = new Map();
  const $ = (id) => {
    if (!fields.has(id)) fields.set(id, { id });
    return fields.get(id);
  };
  let focused;
  const tabs = ["tabFeatures", "tabMembers", "tabInfo"].map((id) =>
    Object.assign($(id), {
      hidden: false,
      focus() {
        focused = id;
      },
      setAttribute() {},
      getAttribute() {
        return id + "Panel";
      },
    }),
  );
  $("tabs").children = tabs;
  fields.set("query", new EventTarget());
  $("list").querySelectorAll = () => [];
  $("members").replaceChildren = (...items) => {
    $("members").items = items;
  };
  $("inheritors").replaceChildren = (...items) => {
    $("inheritors").items = items;
  };
  const document = {
    querySelector: () => ({ cloneNode: () => ({ tag: "svg" }) }),
    createElement: (tag) => ({
      tag,
      dataset: {},
      setAttribute(key, value) {
        this[key] = String(value);
      },
      append(...children) {
        this.children = children;
      },
    }),
  };
  const ctx = { $, window: {}, WORKSPACE: ":workspace", document };
  loadPanel(ctx);
  runInNewContext(
    `
    data.hasWorkspace=true;
    data.members={viewer:"apps/viewer/Cargo.toml",engine:"engine/Cargo.toml"};
    selection={name:"serde"};
    features=()=>{};
    box=(value,on)=>({value,on});
  `,
    ctx,
  );
  $("members").querySelectorAll = () =>
    $("members").items.filter((item) => item.on);
  const right = () =>
    $("tabs").onkeydown({
      key: "ArrowRight",
      target: tabs[0],
      preventDefault() {},
    });
  $("scope").value = "viewer";
  ctx.members();
  assert.equal($("tabMembers").hidden, true);
  assert.equal(runInNewContext('checked("members").join(",")', ctx), "viewer");
  assert.equal($("members").items[0].on, true);
  right();
  assert.equal(focused, "tabInfo");
  $("scope").value = "";
  ctx.members();
  assert.equal($("tabMembers").hidden, false);
  right();
  assert.equal(focused, "tabMembers");
  $("scope").value = ":workspace";
  runInNewContext(
    'selection.refs=[{key:"serde",inheritors:["viewer"],protected:{}}];',
    ctx,
  );
  ctx.members();
  assert.equal($("tabMembers").hidden, false);
  assert.equal($("memberCount").textContent, 1);
  assert.equal($("members").items.length, 0);
  const cards = $("inheritors").items;
  assert.equal(cards?.length, 2);
  const [viewer, engine] = cards.map((card) => card.children[0]);
  assert.equal(viewer.tag, "button");
  const [icon, name, path] = viewer.children;
  assert.equal(icon.tag, "svg");
  assert.equal(name.textContent, "viewer");
  assert.equal(path.textContent, "apps/viewer/Cargo.toml");
  assert.equal(viewer["aria-pressed"], "true");
  assert.equal(engine["aria-pressed"], "false");
  ctx.showTab($("tabMembers"));
  assert.equal($("versionAction").hidden, true);
  assert.equal($("reviewMembers").disabled, true);
  viewer.onclick();
  engine.onclick();
  assert.equal(viewer["aria-pressed"], "false");
  assert.equal(engine["aria-pressed"], "true");
  assert.equal($("reviewMembers").disabled, false);
  const requests = [];
  ctx.request = (op, fields) => requests.push([op, fields]);
  assert.equal(requests.length, 0);
  $("reviewMembers").onclick();
  assert.deepEqual(JSON.parse(JSON.stringify(requests)), [
    [
      "preview",
      {
        action: "membership",
        name: "serde",
        key: "serde",
        changes: { viewer: false, engine: true },
      },
    ],
  ]);
  $("resetMembers").onclick();
  assert.equal($("reviewMembers").disabled, true);
  assert.equal($("inheritors").items[0].children[0]["aria-pressed"], "true");
  runInNewContext(
    'selection.refs[0].inheritors=[];selection.refs[0].protected={engine:"Direct"};',
    ctx,
  );
  ctx.members();
  assert.equal($("inheritors").items.length, 2);
  assert.equal($("inheritors").items[1].children[0].disabled, true);
  assert.equal($("memberCount").textContent, 0);
  $("scope").value = "";
  runInNewContext('selection={name:"serde"};', ctx);
  runInNewContext("data.hasWorkspace=false;data.members={viewer:{}};", ctx);
  ctx.members();
  assert.equal($("tabMembers").hidden, true);
});
test("install destinations require an explicit workspace and a new dependency", () => {
  const { installChoices, dependencySource } = model();
  assert.equal(installChoices(false, null, false), false);
  assert.equal(installChoices(true, dep, false), false);
  assert.equal(installChoices(true, null, true), false);
  assert.equal(installChoices(true, null, false), true);
  assert.equal(dependencySource([dep]), "Direct");
  assert.equal(dependencySource([{ ...dep, shared: true }]), "Workspace");
  assert.equal(dependencySource([dep, { ...dep, shared: true }]), "Mixed");
});
test("feature search spans the panel and remains outside disabled feature controls", () => {
  const web = new URL("../../plugins/crates/web/", import.meta.url);
  const html = readFileSync(new URL("index.html", web), "utf8");
  const search =
    html
      .split('<fieldset id="featureBox">')[0]
      .split('id="featureSearch"')[1] ?? "";
  assert.match(search, /<svg[^>]+aria-hidden="true"/);
  assert.match(
    search,
    /id="filter"[^>]+aria-label="Search features"[^>]+placeholder="Search features"/,
  );
  const css = readFileSync(new URL("catalog.css", web), "utf8");
  assert.match(css, /#filter\s*\{[^}]*width: 100%/);
});
test("feature results scroll independently of search", () => {
  const web = new URL("../../plugins/crates/web/", import.meta.url);
  const html = readFileSync(new URL("index.html", web), "utf8");
  const css = readFileSync(new URL("catalog.css", web), "utf8");
  assert.match(
    html,
    /id="featureSearch"[\s\S]*id="featureList"[\s\S]*id="featureBox"/,
  );
  assert.match(css, /#featureList\s*\{[^}]*overflow-y: auto/);
});
test("the installed version shortcut is beside search outside the disabled feature list", () => {
  const web = new URL("../../plugins/crates/web/", import.meta.url);
  const html = readFileSync(new URL("index.html", web), "utf8");
  const toolbar = html
    .split('id="featureSearch"')[1]
    .split('id="featureList"')[0];
  assert.match(toolbar, /id="editInstalled"[^>]*>[\s\S]*<svg/);
});
test("Workspace uses root declarations, including unused ones, without member-only dependencies or updates", () => {
  const { catalog } = model();
  const project = {
    ...data,
    hasWorkspace: true,
    workspaceDeps: [
      { ...dep, member: null, key: "serde", shared: true },
      { name: "unused", key: "unused", member: null, req: "1", shared: true },
    ],
  };
  const root = catalog(project, results, updates, ":workspace", "");
  assert.deepEqual(
    Array.from(root.installed, (row) => row.name),
    ["serde", "unused"],
  );
  assert.equal(root.installed[0].latest, undefined);
  assert.equal(root.transitive.length, 0);
  assert.equal(
    catalog(
      project,
      results,
      [{ ...dep, shared: true, key: "serde", latest: "2.0.0" }],
      ":workspace",
      "ser",
    ).installed[0].latest,
    "2.0.0",
  );
  assert.ok(
    catalog(project, results, updates, "b", "").installed.some(
      (row) => row.name === "local",
    ),
  );
});
test("the Workspace badge only appears for an individual workspace member", () => {
  const { sourceBadge } = model();
  const workspace = { hasWorkspace: true, members: { a: "a/Cargo.toml" } };
  const inherited = [{ ...dep, shared: true }];
  assert.equal(sourceBadge(workspace, "a", inherited), "Workspace");
  assert.equal(sourceBadge(workspace, ":workspace", inherited), "");
  assert.equal(sourceBadge(workspace, "", inherited), "");
  assert.equal(
    sourceBadge({ ...workspace, hasWorkspace: false }, "a", inherited),
    "",
  );
  assert.equal(sourceBadge(workspace, "a", [dep]), "Direct");
  assert.equal(sourceBadge(workspace, "", [dep, ...inherited]), "Mixed");
});

test("dependency rows own the highlight and only active removal icons turn red", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  assert.match(
    css,
    /\.dependencyRow:is\(:hover, :focus-within\)\s*\{[^}]*background: var\(--openidea-bg-hover/,
  );
  assert.match(
    css,
    /\.dependencyRow > \.item:hover\s*\{[^}]*background: transparent/,
  );
  assert.match(
    css,
    /\.dependencyRow:has\(.+aria-pressed="true".+\),\s*details > \.item\[aria-pressed="true"\]/,
  );
  assert.match(css, /\.rowRemove\s*\{\s*color: var\(--dim\)/);
  assert.match(
    css,
    /\.rowRemove:is\(:hover, :focus-visible\):enabled\s*\{[^}]*--openidea-danger/,
  );
});

test("the trash icon leaves its entire hit area to the row button", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  assert.match(css, /\.rowRemove > svg\s*\{[^}]*pointer-events: none/);
});

test("row actions stay clear of an expanded overlay scrollbar", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  const row = css.match(/^\.dependencyRow\s*\{([^}]+)\}/m)?.[1] ?? "";
  assert.match(row, /padding-inline-end: 20px/);
  assert.match(row, /container-type: inline-size/);
  assert.match(css, /\.item:has\(\.source\) strong\s*\{[^}]*grid-column: 1 \/ -1/);
  assert.match(css, /\.dependencyRow \.rowAction\s*\{[^}]*flex: none/);
});

test("each group pins its header and centers Update all without vertical offsets", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  const header = css.match(/^summary\s*\{([^}]+)\}/m)?.[1] ?? "";
  assert.match(header, /position: sticky/);
  assert.match(header, /top: 0/);
  const button = css.match(/^#updateAll\s*\{([^}]+)\}/m)?.[1] ?? "";
  assert.match(button, /align-items: center/);
  assert.match(header, /padding: 6px 10px/);
  assert.match(button, /margin-inline-start: auto/);
  assert.doesNotMatch(button, /margin-inline(?:-end)?:/);
  assert.doesNotMatch(button, /margin:\s*-/);
});

test("the details icon follows the selected source and leaves member icons alone", () => {
  const fields = new Map();
  fields.set("query", new EventTarget());
  const $ = (id) => {
    if (!fields.has(id)) fields.set(id, { children: [] });
    return fields.get(id);
  };
  const ctx = { $, window: {} };
  loadPanel(ctx);
  for (const [source, expected] of [
    [{ name: "available" }, "registryIcon"],
    [{ registry: false, git: true }, "gitIcon"],
    [{ registry: false }, "localIcon"],
    [{ registry: true, shared: true }, "registryIcon"],
  ]) {
    ctx.showSourceIcon(source);
    for (const id of ["registryIcon", "gitIcon", "localIcon"]) {
      assert.equal($(id).hidden, id !== expected);
    }
  }
});

test("the first group reserves 8px after its disclosure marker in both states", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  const header =
    css.match(/#list > details:first-child > summary\s*\{([^}]+)\}/)?.[1] ?? "";
  assert.match(header, /column-gap: 8px/);
  assert.match(css, /#list > details:first-child\[open\] > summary::before/);
});

test("the first dependency group shares the round tab badge and only selected tabs get a tint", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  const badge =
    css.match(
      /#list > details:first-child > summary small,\s*#tabs span\s*\{([^}]+)\}/,
    )?.[1] ?? "";
  const height = badge.match(/height: ([\d.]+em)/)?.[1];
  assert.ok(height && badge.includes("min-width: " + height));
  assert.match(badge, /border-radius: 999px/);
  assert.match(badge, /background:/);
  assert.match(
    css,
    /#tabs button\[aria-selected="true"\] span\s*\{[^}]*background:[^;]*var\(--link\)/,
  );
});

test("Update all deduplicates visible flagged package versions within the selected scope", () => {
  const { catalog } = model();
  const shared = { ...dep, shared: true, key: "json" };
  const other = { ...dep, member: "b", version: "1.0.7" };
  const log = { ...dep, name: "log" };
  const project = {
    deps: [shared, other, log],
    workspaceDeps: [shared],
    transitive: [],
  };
  const flagged = [shared, shared, other, log].map((d) => ({
    ...d,
    latest: "2.0.0",
  }));
  const specs = (scope, query = "") =>
    Array.from(catalog(project, [], flagged, scope, query).updateSpecs);
  assert.deepEqual(specs(":workspace", "json"), ["serde@1.0.9"]);
  assert.deepEqual(specs("a", "ser"), ["serde@1.0.9"]);
  assert.deepEqual(specs("b"), ["serde@1.0.7"]);
  assert.deepEqual(specs("", "serde"), ["serde@1.0.9", "serde@1.0.7"]);
  assert.deepEqual(specs("", "missing"), []);
});

test("workspace declarations use the blue requirement pill only for declared crates", () => {
  const { versionStatus } = model();
  const status = versionStatus({ req: "^1", version: "1.2.0" }, {}, true);
  assert.equal(status.text, "Declared ^1");
  assert.equal(status.declared, true);
  assert.equal(status.installed, false);
  assert.equal(versionStatus(null, {}, true).declared, false);
  assert.equal(versionStatus(dep, {}).declared, false);
});

test("selected versions inherit the crate name color in both row layouts", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  const rule = css.split("}").find((block) =>
    block.includes('.item[aria-pressed="true"] > small'),
  );
  assert.ok(rule);
  assert.match(rule, /\.item\[aria-pressed="true"\] ~ small/);
  assert.match(rule, /color:\s*inherit;/);
});

test("plain and explicit name searches filter the registry page and dependencies", () => {
  for (const query of ["SER", "name: ser"]) {
    const groups = model().catalog(data, [...results, {name:"serde_json"}], [], "", query);
    assert.equal(groups.installed[0].name, "serde");
    assert.deepEqual(Array.from(groups.available, r => r.name), ["serde_json"]);
  }
});

test("registry filters group matches by crate identity, including nested categories", () => {
  for (const query of ["keyword:serialization", "category:development-tools::cargo-plugins"]) {
    const groups = model().catalog(data, results, [], "", query);
    assert.deepEqual(Array.from(groups.installed, r => r.name), ["serde"]);
    assert.deepEqual(Array.from(groups.available, r => r.name), ["rand"]);
    assert.equal(groups.transitive[0].name, "log");
  }
});

test("combined searches require registry membership and every name fragment", () => {
  const groups = model().catalog(
    data,
    [{ name: "serde_json" }, { name: "other_json" }, { name: "serde" }],
    [],
    "",
    "json keyword:serialization name:ser category:no-std",
  );
  assert.equal(groups.installed.length, 0);
  assert.deepEqual(
    Array.from(groups.available, (r) => r.name),
    ["serde_json"],
  );
});

test("update rows use oldest installed publication first, unknown dates last", () => {
  const { catalog } = model();
  const deps = ["alpha", "bravo", "zulu", "delta", "charlie"].map((name) => ({
    ...dep,
    name,
    key: name,
    shared: true,
  }));
  const updates = deps
    .slice(1)
    .map((d, i) => ({
      ...d,
      installedAt: [
        null,
        "2020-01-01T00:00:00Z",
        "2025-01-01T00:00:00Z",
        "2025-01-01T00:00:00Z",
      ][i],
      latest: "2.0.0",
    }));
  for (const scope of ["a", ":workspace", ""]) {
    const group = catalog(
      { deps, workspaceDeps: deps, transitive: [] },
      [],
      updates,
      scope,
      "",
    );
    assert.deepEqual(
      Array.from(group.installed, (r) => r.name),
      ["zulu", "charlie", "delta", "bravo", "alpha"],
    );
  }
});

test("an update is breaking on the same pairs the plugin calls another line", () => {
  const { isBreaking } = model();
  const lines = JSON.parse(
    readFileSync(
      new URL(
        "../../plugins/crates/src/tests/version-lines.json",
        import.meta.url,
      ),
      "utf8",
    ),
  );
  for (const [from, to, same] of lines)
    assert.equal(isBreaking(from, to), !same, `${from} ${to}`);
  assert.equal(isBreaking("1.0.0, 2.0.0", "2.1.0"), true);
  assert.equal(isBreaking(undefined, "2.0.0"), false);
});
