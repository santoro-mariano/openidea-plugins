import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInContext, createContext } from "node:vm";

const MEMBERS = 40;
const SHARED = 60;
const SAMPLES = 50;
const web = new URL("../../plugins/crates/web/", import.meta.url);

function element(tag) {
  return {
    tag,
    dataset: {},
    children: [],
    setAttribute() {},
    removeAttribute() {},
    addEventListener() {},
    querySelectorAll: () => [],
    cloneNode: () => element(tag),
    replaceChildren(...nodes) {
      this.children = nodes;
    },
    append(...nodes) {
      this.children.push(...nodes);
    },
  };
}

function loadPage() {
  const elements = new Map();
  const $ = (id) => {
    if (!elements.has(id))
      elements.set(id, Object.assign(element(id), { value: "" }));
    return elements.get(id);
  };
  const context = createContext({
    $,
    window: {},
    document: {
      createElement: element,
      querySelector: () => element("svg"),
    },
  });
  const html = readFileSync(new URL("index.html", web), "utf8");
  for (const [, name] of html.matchAll(/<script src="([^"]+)"/g))
    if (name !== "bridge.js")
      runInContext(readFileSync(new URL(name, web), "utf8"), context);
  return { context, $ };
}

function workspace() {
  const numbered = (prefix, count) =>
    Array.from(
      { length: count },
      (_, i) => prefix + String(i).padStart(2, "0"),
    );
  const members = numbered("member", MEMBERS);
  const shared = numbered("shared", SHARED);
  const declared = {
    registry: true,
    shared: true,
    version: "1.0.0",
    req: "^1",
    defaults: true,
    features: [],
  };
  const deps = members.flatMap((member) =>
    shared.map((name) => ({
      ...declared,
      name,
      key: name,
      member,
      kind: "normal",
    })),
  );
  return {
    data: {
      members: Object.fromEntries(
        members.map((member) => [member, member + "/Cargo.toml"]),
      ),
      deps,
      workspaceDeps: shared.map((name) => ({
        ...declared,
        name,
        key: name,
        inheritors: members,
        protected: {},
      })),
      transitive: [],
      hasWorkspace: true,
      resolved: true,
    },
    updates: deps
      .filter((_, i) => i % 4 === 0)
      .map((dep) => ({ ...dep, latest: "1.1.0", installedAt: null })),
  };
}

const { context, $ } = loadPage();
context.fixture = workspace();
runInContext("data = fixture.data; updates = fixture.updates;", context);

const once = process.argv.includes("--once");
const rowsDrawn = () =>
  ($("list").children[0]?.children ?? []).filter((node) =>
    ["item", "dependencyRow"].includes(node.className),
  ).length;

for (const [label, scope] of [
  ["workspace", ":workspace"],
  ["all members", ""],
  ["one member", "member00"],
]) {
  $("scope").value = scope;
  const times = [];
  for (let i = 0; i < (once ? 1 : SAMPLES); i++) {
    const start = performance.now();
    context.list();
    times.push(performance.now() - start);
    assert.equal(rowsDrawn(), SHARED, "rows drawn for " + label);
  }
  if (once) continue;
  times.sort((a, b) => a - b);
  console.log(
    `list() ${label}: median ${times[SAMPLES >> 1].toFixed(3)} ms, ` +
      `min ${times[0].toFixed(3)} ms (${SAMPLES} runs)`,
  );
}
