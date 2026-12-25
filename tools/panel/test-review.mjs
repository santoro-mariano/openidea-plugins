import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

function review() {
  const src = readFileSync(
    new URL("../../plugins/crates/web/review.js", import.meta.url),
    "utf8",
  );
  const ctx = { window: {} };
  runInNewContext(src, ctx);
  return ctx;
}

test("review separates files and commands and tracks both line numbers across hunks", () => {
  const { parseReview } = review();
  const plan = parseReview({
    files: { "Cargo.toml": "", "lib/Cargo.toml": "lib" },
    preview: [
      "--- Cargo.toml",
      "+++ Cargo.toml",
      "@@ -4,2 +4,2 @@",
      " [dependencies]",
      "-x = 1",
      "+x = 2",
      "@@ -12 +12,0 @@",
      "-<script>",
      "--- lib/Cargo.toml",
      "+++ lib/Cargo.toml",
      "@@ -0,0 +1 @@",
      "+x.workspace = true",
      "",
      "$ cargo tree",
    ].join("\n"),
  });
  assert.equal(plan.files.length, 2);
  const [root, lib] = plan.files;
  assert.equal(root.path, "Cargo.toml");
  assert.equal(root.added, 1);
  assert.equal(root.removed, 2);
  assert.equal(lib.member, "lib");
  assert.equal(plan.commands, "$ cargo tree");
  assert.deepEqual(
    Array.from(
      root.lines.filter((l) => l.type !== "gap"),
      (l) => [l.old, l.new, l.text],
    ),
    [
      [4, 4, "[dependencies]"],
      [5, null, "x = 1"],
      [null, 5, "x = 2"],
      [12, null, "<script>"],
    ],
  );
  assert.equal(lib.lines.at(-1).new, 1);
});

test("dry runs stay readable and cannot masquerade as manifest diffs", () => {
  const { parseReview } = review();
  const preview = "$ cargo update\n--- Cargo.toml\n+++ Cargo.toml\n+hint";
  const plan = parseReview({ preview });
  assert.equal(plan.files.length, 0);
  assert.equal(plan.commands, preview);
});

test("review page uses an app dialog with safe defaults", () => {
  const web = new URL("../../plugins/crates/", import.meta.url);
  const read = (path) => readFileSync(new URL(path, web), "utf8");
  assert.match(
    read("plugin.toml"),
    /\[\[contributes.dialogs\]\][\s\S]*id = "cargo-review"[\s\S]*web = "web\/review.html"/,
  );
  assert.doesNotMatch(read("web/index.html"), /<dialog/);
  assert.match(read("web/review.html"), /id="cancel" autofocus/);
  assert.match(read("web/review.html"), /id="apply" disabled/);
  assert.doesNotMatch(read("web/review.js"), /innerHTML/);
  assert.match(read("web/review.css"), /body\s*\{[^}]*height: 100vh/);
});

test("incomplete or repeated diffs cannot be approved", () => {
  const { parseReview } = review();
  const files = { "Cargo.toml": "", "app/Cargo.toml": "app" };
  const diff = "--- Cargo.toml\n+++ Cargo.toml\n@@ -1 +0,0 @@\n-x\n";
  assert.throws(() => parseReview({ files, preview: diff + diff }));
  assert.throws(() => parseReview({ files, preview: diff }));
});

test("the dialog requests its preview and waits for the IDE before closing on apply", () => {
  const ctx = review();
  const sent = [],
    fields = {};
  const element = () => ({
    replaceChildren() {},
    append() {},
    click() {
      this.onclick();
    },
  });
  ctx.document = {
    getElementById: (id) => (fields[id] ??= element()),
    createElement: element,
  };
  fields.files = { querySelectorAll: () => [] };
  fields.apply = { disabled: true, dataset: {} };
  let receive;
  ctx.startReview({
    postMessage: (text) => sent.push(text),
    onMessage: (fn) => (receive = fn),
    dialog: { close: () => sent.push("close") },
  });
  assert.deepEqual(sent, ["review:ready"]);
  assert.equal(fields.apply.disabled, true);
  receive(
    "review:data:" +
      JSON.stringify({
        token: "123",
        preview: "$ cargo update",
        title: "Update crate",
      }),
  );
  assert.equal(fields.path.textContent, "Cargo dry run");
  assert.equal(fields.apply.disabled, false);
  fields.apply.onclick();
  assert.equal(fields.apply.disabled, true);
  assert.equal(sent.at(-1), "review:apply:123");
  receive("review:close");
  assert.equal(sent.at(-1), "close");
  fields.apply.disabled = false;
  receive("review:data:null");
  assert.equal(fields.title.textContent, "Preview unavailable");
  assert.equal(fields.apply.disabled, true);
});

test("TOML highlighting preserves manifest text and quoted comment markers", () => {
  const { highlightToml } = review();
  const lines = [
    "[workspace.dependencies] # shared",
    '  my-crate = { version = "1.2#3", optional = true, count = 42 }',
    "features = [",
    "  'a#b',",
    '  "<script>",',
    "]",
    "x.workspace = false",
  ];
  const rows = highlightToml(lines.map((text) => ({ type: "context", text })));
  assert.deepEqual(
    Array.from(rows, (row) => row.map((t) => t.text).join("")),
    lines,
  );
  const colored = (index, kind) =>
    Array.from(
      rows[index].filter((t) => t.kind === kind),
      (t) => t.text,
    );
  assert.deepEqual(colored(0, "section"), ["[workspace.dependencies]"]);
  assert.deepEqual(colored(0, "comment"), ["# shared"]);
  assert.deepEqual(colored(1, "key"), [
    "my-crate",
    "version",
    "optional",
    "count",
  ]);
  assert.deepEqual(colored(1, "string"), ['"1.2#3"']);
  assert.deepEqual(colored(1, "boolean"), ["true"]);
  assert.deepEqual(colored(1, "number"), ["42"]);
  assert.deepEqual(colored(3, "string"), ["'a#b'"]);
  assert.deepEqual(colored(4, "string"), ['"<script>"']);
  assert.deepEqual(colored(6, "boolean"), ["false"]);
});

test("multiline strings track the two diff sides independently and reset at gaps", () => {
  const rows = review().highlightToml([
    { type: "removed", text: 'description = """old' },
    { type: "added", text: "enabled = true" },
    { type: "removed", text: '# text"""' },
    { type: "context", text: "body = '''" },
    { type: "context", text: "key = false" },
    { type: "gap" },
    { type: "context", text: "key = false" },
  ]);
  assert.equal(rows[1].at(-1).kind, "boolean");
  assert.equal(rows[2][0].kind, "string");
  assert.equal(rows[4][0].kind, "string");
  assert.equal(rows[6].at(-1).kind, "boolean");
});

test("Cargo dry runs highlight package changes and diagnostics without changing output", () => {
  const raw = [
    "$ cargo update -p embassy-time@0.5.1 --precise 0.5.2",
    "Updating crates.io index",
    "     Locking 2 packages to highest Rust 1.100.1 compatible versions",
    "    Updating embassy-time v0.5.1 -> v0.5.2",
    "      Adding foo v1.0.0-rc.1",
    "    Removing bar v2.0.0",
    "note: pass --verbose to see 18 unchanged dependencies",
    "warning: not updating lockfile due to dry run",
    "error[E001]: <script>  ",
    "\tother <b>output</b>",
    "",
  ].join("\r\n");
  const tokens = review().highlightCargo(raw);
  assert.equal(tokens.map((t) => t.text).join(""), raw);
  const styled = (kind) =>
    Array.from(
      tokens.filter((t) => t.kind === kind),
      (t) => t.text,
    );
  assert.deepEqual(styled("crate"), [
    "embassy-time",
    "embassy-time",
    "foo",
    "bar",
  ]);
  assert.deepEqual(styled("old"), ["0.5.1", "v0.5.1", "v2.0.0"]);
  assert.deepEqual(styled("new"), ["0.5.2", "v0.5.2", "v1.0.0-rc.1"]);
  assert.deepEqual(styled("warning"), ["warning:"]);
  assert.deepEqual(styled("error"), ["error[E001]:"]);
  assert.ok(styled("command").includes("--precise"));
});

test("a crate named with its source keeps the colors of its name and version", () => {
  const raw =
    "$ cargo update -p registry+https://github.com/rust-lang/crates.io-index#sample@1.0.0 --precise 1.1.0";
  const tokens = review().highlightCargo(raw);
  assert.equal(tokens.map((t) => t.text).join(""), raw);
  const styled = (kind) =>
    Array.from(
      tokens.filter((t) => t.kind === kind),
      (t) => t.text,
    );
  assert.deepEqual(styled("crate"), ["sample"]);
  assert.deepEqual(styled("old"), ["1.0.0"]);
  assert.deepEqual(styled("new"), ["1.1.0"]);
});

test("command tab preserves trailing whitespace and recognizes separate Cargo invocations", () => {
  const { parseReview, highlightCargo } = review();
  const raw =
    "$ cargo tree --workspace --depth 0\n$ cargo add log@=0.4.1 -p app  \n";
  const { commands } = parseReview({
    files: { "Cargo.toml": "" },
    preview: "--- Cargo.toml\n+++ Cargo.toml\n@@ -1 +1 @@\n-a=1\n+a=2\n" + raw,
  });
  assert.equal(commands, raw);
  const tokens = highlightCargo(commands);
  assert.equal(tokens.map((t) => t.text).join(""), raw);
  assert.ok(
    tokens.some((t) => t.kind === "command" && t.text === "--workspace"),
  );
  assert.ok(tokens.some((t) => t.kind === "crate" && t.text === "log"));
});

test("unrecognized Cargo package arguments remain intact", () => {
  const raw = "$ cargo update -p other@prefix@1.2.3";
  assert.equal(
    review()
      .highlightCargo(raw)
      .map((t) => t.text)
      .join(""),
    raw,
  );
});
