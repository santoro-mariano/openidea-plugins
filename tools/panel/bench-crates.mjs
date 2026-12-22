import assert from "node:assert/strict";
import { runInContext, createContext } from "node:vm";
import { loadPanel, panelScripts } from "./crates-page.mjs";

const MEMBERS = 40;
const SHARED = 60;
const SAMPLES = 50;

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
  loadPanel(context, ["catalog.js", ...panelScripts()]);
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

// The review of an update of every crate, each named with its source.
function commandOutput() {
  const source = "registry+https://github.com/rust-lang/crates.io-index#";
  const names = Array.from({ length: SHARED }, (_, i) => "shared" + i);
  return [
    "$ cargo update " +
      names.map((name) => `-p ${source}${name}@1.0.0`).join(" "),
    ...names.map((name) => `    Updating ${name} v1.0.0 -> v1.1.0`),
  ].join("\n");
}

// `run` returns the check of its result, which is not timed.
function measure(label, run) {
  const times = [];
  for (let i = 0; i < (once ? 1 : SAMPLES); i++) {
    const start = performance.now();
    const check = run();
    times.push(performance.now() - start);
    check();
  }
  if (once) return;
  times.sort((a, b) => a - b);
  console.log(
    `${label}: median ${times[SAMPLES >> 1].toFixed(3)} ms, ` +
      `min ${times[0].toFixed(3)} ms (${SAMPLES} runs)`,
  );
}

for (const [label, scope] of [
  ["workspace", ":workspace"],
  ["all members", ""],
  ["one member", "member00"],
]) {
  $("scope").value = scope;
  measure("list() " + label, () => {
    context.list();
    return () => assert.equal(rowsDrawn(), SHARED, "rows drawn for " + label);
  });
}

const review = { window: {} };
loadPanel(review, ["review.js"]);
const output = commandOutput();
measure("highlightCargo()", () => {
  const tokens = review.highlightCargo(output);
  return () => {
    const crates = tokens.filter((token) => token.kind === "crate");
    assert.equal(crates.length, SHARED * 2, "crates colored");
  };
});
