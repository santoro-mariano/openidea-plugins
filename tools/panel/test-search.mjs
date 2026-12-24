import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { test } from "node:test";
import { loadPanel, panelScripts } from "./crates-page.mjs";

function panel() {
  const elements = new Map(),
    timers = new Map(),
    sent = [];
  elements.set("query", Object.assign(new EventTarget(), { value: "" }));
  const $ = (id) => {
    if (!elements.has(id))
      elements.set(id, {
        value: "",
        children: [],
        querySelectorAll: () => [],
      });
    return elements.get(id);
  };
  const ctx = {
    $,
    window: {},
    WORKSPACE: ":workspace",
    setTimeout(fn, delay) {
      timers.set(fn, delay);
      return fn;
    },
    clearTimeout(fn) {
      timers.delete(fn);
    },
    request(op, fields) {
      sent.push([op, fields.query]);
      ctx.report({ busy: op });
    },
  };
  loadPanel(ctx, ["catalog.js", ...panelScripts()]);
  runInNewContext("list = () => {};", ctx);
  const type = (value, isComposing = false) => {
    $("query").value = value;
    $("query").oninput({ isComposing });
  };
  const flush = () => {
    for (const [fn, delay] of timers) {
      assert.equal(delay, 350);
      timers.delete(fn);
      fn();
    }
  };
  return {
    $,
    type,
    flush,
    sent,
    ctx,
    report: ctx.report,
    results: () => runInNewContext("results.length", ctx),
  };
}

test("typing coalesces searches and clearing restores popular crates", () => {
  const { type, flush, sent, report } = panel();
  type("se");
  type("ser");
  type(" serde ");
  assert.deepEqual(sent, []);
  flush();
  assert.deepEqual(sent, [["search", "serde"]]);
  report({ done: true });
  type("");
  flush();
  assert.deepEqual(sent.at(-1), ["search", ""]);
});

test("crate search has an inline magnifier and no submit button", () => {
  const html = readFileSync(
    new URL("../../plugins/crates/web/index.html", import.meta.url),
    "utf8",
  );
  const field = html.split('id="search"')[1].split("</div>")[0];
  assert.doesNotMatch(field, /<button/);
  assert.match(field, /<svg[^>]+aria-hidden="true"[\s\S]*id="query"/);
});

test("Enter submits immediately and cancels pending timers", () => {
  const { $, type, flush, sent, report } = panel();
  type("log");
  $("query").onkeydown({ key: "Enter" });
  assert.deepEqual(sent, [["search", "log"]]);
  report({ done: true });
  flush();
  assert.deepEqual(sent, [["search", "log"]]);
});

test("stale responses and queued partial searches are discarded", () => {
  const { type, flush, sent, report, results } = panel();
  type("a");
  flush();
  type("ab");
  flush();
  type("abc");
  report({ results: [{ name: "a" }] });
  report({ done: true });
  assert.equal(results(), 0);
  assert.deepEqual(sent, [["search", "a"]]);
  flush();
  assert.deepEqual(sent.at(-1), ["search", "abc"]);
  report({ results: [{ name: "abc" }] });
  assert.equal(results(), 1);
});

function renderPanel() {
  const sent = [];
  const element = (tag) => ({
    tag,
    dataset: {},
    setAttribute(key, value) {
      this[key] = value;
    },
    removeAttribute(key) {
      delete this[key];
    },
    click() {
      this.onclick();
    },
    scrollIntoView() {},
    querySelectorAll: () => [],
    children: [],
    replaceChildren(...nodes) {
      this.children = nodes;
    },
    append(...nodes) {
      this.children.push(...nodes);
    },
  });
  const elements = new Map();
  elements.set("query", Object.assign(new EventTarget(), { value: "" }));
  const $ = (id) => {
    if (!elements.has(id)) elements.set(id, element(id));
    return elements.get(id);
  };
  const ctx = {
    $,
    window: {},
    document: {
      createElement: element,
      querySelector: () => ({ cloneNode: () => element("svg") }),
    },
    WORKSPACE: ":workspace",
    sourceBadge: () => "",
    URL,
    openidea: { postMessage: (msg) => sent.push(msg) },
  };
  loadPanel(ctx, ["catalog.js"]);
  ctx.sourceBadge = () => "";
  loadPanel(ctx);
  return { ctx, $, sent };
}

test("row shortcuts preview the clicked dependency without selecting it", () => {
  for (const scope of [":workspace", "app", ""]) {
    const { ctx, $, sent } = renderPanel();
    $("scope").value = scope;
    ctx.request = (op, fields) => sent.push({ op, ...fields });
    ctx.choose = () => assert.fail("opened details");
    runInNewContext('selection = {name:"other"}', ctx);
    const root = scope === ":workspace";
    const dep = {
      name: "time",
      key: root ? "clock" : "time",
      member: "app",
      kind: "dev",
      registry: true,
      shared: root,
      version: "1.0.0",
      req: "^1.0.0",
      defaults: false,
      features: ["std"],
    };
    const row = { name: dep.name, key: dep.key, refs: [dep], latest: "1.1.0" };
    const line = ctx.group("Installed", [row], "").children[1];
    const [select, update, current, remove] = line.children;
    assert.equal(select.tag, "button");
    assert.equal(select.children.length, 1);
    assert.equal(select.children[0].textContent, row.key);
    assert.equal(update.tag, "button");
    assert.equal(current.tag, "small");
    assert.equal(current.textContent, dep.version);
    assert.match(update["aria-label"], /Update .*1\.1\.0/);
    assert.match(remove["aria-label"], /Remove /);
    update.onclick();
    remove.onclick();
    assert.equal(sent.length, 2);
    for (const request of sent) {
      assert.equal(request.op, "preview");
      assert.equal(request.name, "time");
      assert.equal(request.key, dep.key);
      assert.equal(request.kind, root ? "normal" : "dev");
      assert.equal(request.destination, root ? "root" : "member");
      assert.deepEqual([...request.members], root ? [] : ["app"]);
    }
    assert.equal(sent[0].action, root ? "update" : "upgrade");
    assert.equal(sent[0].version, "1.1.0");
    assert.equal(sent[0].defaults, false);
    assert.deepEqual([...sent[0].features], ["std"]);
    assert.equal(sent[1].action, "remove");
    assert.equal(sent[1].version, "");
    runInNewContext('memberChanges.set("app",false)', ctx);
    remove.onclick();
    assert.equal(sent.length, 2);
  }
});

test("the source and current version separate Update from Remove", () => {
  const { ctx, $ } = renderPanel();
  $("scope").value = "app";
  ctx.sourceBadge = () => "Workspace";
  const dep = {
    name: "time",
    member: "app",
    registry: true,
    shared: true,
    version: "1.0.0",
  };
  const row = { name: dep.name, refs: [dep], latest: "1.1.0" };
  const line = ctx.group("Installed", [row], "").children[1];
  assert.deepEqual(
    line.children.map((el) => el.className || el.tag),
    ["item", "rowAction new", "source", "small", "rowAction rowRemove"],
  );
});

test("row shortcuts respect scope, declaration type and update availability", () => {
  const { ctx, $ } = renderPanel();
  runInNewContext("data.hasWorkspace = true", ctx);
  const dep = {
    name: "serde",
    key: "serde",
    member: "app",
    kind: "normal",
    registry: true,
    shared: true,
  };
  const line = (refs, latest) =>
    ctx.group("Installed", [{ name: "serde", refs, latest }], "").children[1];
  $("scope").value = "";
  assert.equal(line([dep]).className, "item");
  $("scope").value = "app";
  assert.equal(line([dep, dep]).className, "item");
  assert.equal(line([{ ...dep, target: "cfg(unix)" }]).className, "item");
  assert.equal(line().className, "item");
  assert.equal(line([dep]).children.length, 2);
  assert.equal(line([{ ...dep, registry: false }]).children.length, 2);
  const sent = [];
  ctx.request = (op, fields) => sent.push({ op, ...fields });
  line([dep], "1.1.0").children[1].onclick();
  assert.equal(sent[0].action, "update");
});

test("workspace removal previews the selected key and waits for confirmation", () => {
  const { ctx, $, sent } = renderPanel();
  ctx.WORKSPACE = $("scope").value = ":workspace";
  ctx.request = (op, fields) => sent.push({ op, ...fields });
  $("features").querySelectorAll = $("members").querySelectorAll = () => [];
  const pills = new Set();
  $("installed").classList = {
    toggle(name, on) {
      if (on) pills.add(name);
      else pills.delete(name);
    },
  };
  $("kind").value = "normal";
  runInNewContext(
    'showSourceIcon = filterFlags = () => {}; selection={name:"time",key:"clock",refs:[{registry:false, req:"^1", inheritors:["a"]}]}; controls()',
    ctx,
  );
  assert.equal($("remove").hidden, false);
  assert.equal($("removeLabel").textContent, "Remove from workspace");
  assert.equal($("installed").textContent, "Declared ^1");
  assert.deepEqual([...pills], ["declaredPill"]);
  runInNewContext('memberChanges.set("a",false); memberControls()', ctx);
  assert.equal($("remove").disabled, true);
  runInNewContext("memberChanges.clear(); memberControls()", ctx);
  assert.equal($("remove").disabled, false);
  $("remove").onclick();
  assert.equal(sent[0].op, "preview");
  assert.equal(sent[0].destination, "root");
  assert.equal(sent[0].key, "clock");
  assert.equal(sent[0].action, "remove");
  ctx.report({
    preview: "diff",
    summary: "Remove clock",
    confirmation: "Remove from workspace",
    token: "preview-id",
  });
  assert.equal(sent[1], "review:open");
  ctx.reviewMessage("review:ready");
  ctx.reviewMessage("review:apply:old");
  assert.equal(sent.length, 2);
  ctx.reviewMessage("review:apply:preview-id");
  ctx.reviewMessage("review:closed");
  assert.equal(sent.length, 3);
  assert.equal(sent[2].op, "apply");
  assert.equal(sent[2].token, "preview-id");
});

test("closing a review cancels once and ignores late confirmations", () => {
  const { ctx, sent } = renderPanel();
  ctx.request = (op) => sent.push(op);
  ctx.report({ preview: "$ cargo update", token: "abc" });
  ctx.reviewMessage("review:closed");
  ctx.reviewMessage("review:apply:abc");
  assert.deepEqual(sent, ["review:open", "cancel"]);
});

// A page with one request log, past the first workspace load.
function oneClick() {
  const page = renderPanel();
  const { ctx, sent } = page;
  ctx.request = (op, fields) => {
    sent.push({ op, ...fields });
    ctx.report({ busy: op });
  };
  ctx.options = () => {};
  runInNewContext("reset = list = () => {};", ctx);
  const reply = (msg) => {
    ctx.report(msg);
    ctx.report({ done: true });
  };
  const change = (dep = {}, version = "1.1.0", fields = {}) => {
    ctx.previewDependency(
      { name: "time" },
      { name: "time", version: "1.0.0", ...dep },
      false,
      { destination: "member", members: ["app"], version, ...fields },
    );
  };
  const ops = () => sent.map((item) => item.op ?? item);
  return { ...page, reply, change, ops };
}

test("a quick change applies without the review and offers Undo", () => {
  const { $, reply, change, ops, sent } = oneClick();
  change();
  reply({ preview: "diff", token: "a", quick: true });
  assert.deepEqual(ops(), ["preview", "apply"]);
  assert.equal(sent[1].token, "a");
  reply({
    diff: "d",
    error: null,
    moves: "Also moves time to 1.1.0 in b.",
    undo: "",
  });
  assert.equal(ops().at(-1), "workspace");
  assert.equal($("lastChange").hidden, false);
  assert.equal(
    $("lastText").textContent,
    "time updated to 1.1.0. Also moves time to 1.1.0 in b.",
  );
  assert.equal($("undo").hidden, false);
});

test("without quick the review opens, also after a failed one-click change", () => {
  const { ctx, $, reply, change, ops } = oneClick();
  change();
  reply({ preview: "diff", token: "a", quick: true });
  reply({ diff: "No changes.", error: "resolver said no", moves: "", undo: "x" });
  assert.equal($("diff").textContent, "No changes.");
  assert.notEqual($("lastChange").hidden, false);
  // The workspace is read again, then the error returns to the footer.
  ctx.report({ done: true });
  assert.match($("status").textContent, /resolver said no/);
  change();
  reply({ preview: "diff", token: "b" });
  assert.equal(ops().at(-1), "review:open");
});

test("a reviewed change shows its diff, who moved, and Undo", () => {
  const { ctx, $, reply, change, ops } = oneClick();
  change({}, "2.0.0");
  reply({ preview: "diff", token: "a", quick: false });
  ctx.reviewMessage("review:apply:a");
  assert.equal(ops().at(-1), "apply");
  reply({ diff: "d", error: null, moves: "Also moves time.", undo: "" });
  assert.equal($("diff").textContent, "d");
  assert.equal($("lastText").textContent, "Changes applied. Also moves time.");
  assert.equal($("lastChange").hidden, false);
});

test("Undo restores, and a reason replaces the button", () => {
  const { $, reply, change, ops } = oneClick();
  change();
  reply({ preview: "diff", token: "a", quick: true });
  reply({
    diff: "d",
    error: null,
    moves: "",
    undo: "Undo is not offered: this change created Cargo.lock.",
  });
  assert.equal($("undo").hidden, true);
  assert.equal(
    $("lastText").textContent,
    "time updated to 1.1.0. Undo is not offered: this change created Cargo.lock.",
  );
  reply({ done: true });
  $("undo").onclick();
  assert.equal(ops().at(-1), "undo");
  reply({ diff: "d", undone: true });
  assert.equal($("lastChange").hidden, true);
  assert.equal(ops().at(-1), "workspace");
});

test("Undo clicked during a change does not undo that change", () => {
  const workspace = { members: {}, deps: [], canUndo: true };
  const done = { diff: "d", error: null, moves: "", undo: "" };
  for (const quick of [true, false])
    for (const clicked of ["preview", "apply"]) {
      const { ctx, $, reply, change, ops } = oneClick();
      const what = `quick: ${quick}, clicked during ${clicked}`;
      const reload = () => {
        for (const [op, answer] of [
          ["workspace", workspace],
          ["updates", { updates: [] }],
          ["search", { results: [] }],
        ]) {
          assert.equal(ops().at(-1), op, what);
          reply(answer);
        }
      };
      const click = (op) => {
        assert.equal(ops().at(-1), op, what);
        if (op === clicked) $("undo").onclick();
      };
      change();
      reply({ preview: "diff", token: "a", quick: true });
      reply(done);
      reload();
      assert.equal($("undo").hidden, false, what);
      const before = ops().length;

      change({}, "1.2.0");
      click("preview");
      reply({ preview: "diff", token: "b", quick });
      if (!quick) ctx.reviewMessage("review:apply:b");
      click("apply");
      reply(done);
      reload();
      assert.equal($("undo").hidden, false, what);
      assert.deepEqual(
        ops().slice(before),
        [
          "preview",
          ...(quick ? [] : ["review:open"]),
          "apply",
          "workspace",
          "updates",
          "search",
        ],
        what,
      );
    }
});

test("a breaking update is marked on the row", () => {
  const { ctx, $ } = renderPanel();
  $("scope").value = "app";
  const dep = { name: "time", member: "app", registry: true, shared: true };
  const update = (version, latest) =>
    ctx.group(
      "Installed",
      [{ name: "time", refs: [{ ...dep, version }], latest }],
      "",
    ).children[1].children[1];
  assert.equal(update("1.0.0", "1.1.0").className, "rowAction new");
  const breaking = update("1.0.0", "2.0.0");
  assert.equal(breaking.className, "rowAction new breaking");
  assert.match(breaking["aria-label"], /breaking version/);
});

test("a row of several entries is breaking when one of them is", () => {
  const { ctx, $ } = renderPanel();
  $("scope").value = "";
  const badge = (fields) => {
    const row = { name: "time", latest: "2.1.0", ...fields };
    const item = ctx.group("Installed", [row], "").children[1];
    return item.children.find((node) => node.textContent === "↑ 2.1.0");
  };
  for (const [versions, breaking] of [
    [["2.0.0", "2.0.0"], false],
    [["2.0.0", "1.0.0", "2.0.0"], true],
    [["2.0.0", "2.0.0, 1.0.0"], true],
    [["2.0.0", "", undefined], false],
    [["", "1.0.0"], true],
  ]) {
    const refs = versions.map((version) => ({ name: "time", version }));
    const { className, title } = badge({ refs });
    assert.equal(className, breaking ? "new breaking" : "new", versions.join());
    assert.equal(
      title,
      breaking ? "Breaking update available" : "Update available",
    );
  }
  // Only the entries of the members count.
  const transitive = badge({ version: "1.0.0", parents: ["app"] });
  assert.equal(transitive.className, "new");
});

test("an inherited update past the requirement previews the workspace change", () => {
  const { ctx, $, reply, change, ops, sent } = oneClick();
  $("scope").value = "app";
  change({ shared: true, key: "time" }, "2.0.0");
  reply({ error: "Change this shared requirement.", sharedRequirement: true });
  assert.deepEqual(ops(), ["preview", "preview"]);
  const { op, action, destination, members, kind, key, version } = sent[1];
  assert.deepEqual(
    { op, action, destination, members: [...members], kind, key, version },
    {
      op: "preview",
      action: "update",
      destination: "root",
      members: [],
      kind: "normal",
      key: "time",
      version: "2.0.0",
    },
  );
  assert.doesNotMatch($("status").textContent, /shared requirement/);
  reply({ preview: "diff", token: "a", quick: false });
  assert.equal(ops().at(-1), "review:open");
  assert.equal($("scope").value, "app");
  ctx.reviewMessage("review:closed");
});

test("the default features choice is sent only when the user changed it", () => {
  const { ctx, $, sent } = renderPanel();
  ctx.request = (op, fields) => sent.push(JSON.parse(JSON.stringify(fields)));
  $("scope").value = "";
  $("kind").value = "normal";
  $("version").value = "1.1.0";
  $("members").querySelectorAll = () => [{ value: "app" }];
  for (const [refs, checked, expected] of [
    [[{ defaults: true }], true, undefined],
    [[{ defaults: true }], false, false],
    [[{ defaults: false }], false, undefined],
    [[{ defaults: false }], true, true],
    [undefined, true, true],
    [undefined, false, false],
  ]) {
    ctx.row = {
      name: "time",
      refs: refs?.map((dep) => ({
        member: "app",
        kind: "normal",
        version: "1.0.0",
        ...dep,
      })),
    };
    $("defaults").checked = checked;
    $("primary").disabled = false;
    runInNewContext("selection = row", ctx);
    ctx.preview(false);
    assert.equal(sent.at(-1).defaults, expected, JSON.stringify(refs));
  }
});

test("features of an inherited dependency can change with its version", () => {
  const { ctx, $ } = renderPanel();
  $("scope").value = "app";
  $("kind").value = "normal";
  $("version").value = "1.1.0";
  $("members").querySelectorAll = () => [{ value: "app" }];
  $("installed").classList = { toggle() {} };
  runInNewContext(
    'showSourceIcon = filterFlags = () => {}; versions = [{version:"1.1.0"}]; selection={name:"time",refs:[{member:"app", kind:"normal", shared:true, version:"1.0.0", features:[]}]}; controls()',
    ctx,
  );
  assert.equal($("featureBox").disabled, false);
});

test("a member change that keeps its feature choices adds no sentence", () => {
  const { $, reply, change } = oneClick();
  const dep = { shared: true, features: [], defaults: true };
  change(dep, "1.1.0", { features: ["late"] });
  reply({ preview: "diff", token: "a", quick: true });
  reply({ diff: "d", error: null, moves: "", undo: "" });
  assert.equal($("lastText").textContent, "time updated to 1.1.0");
});

test("the workspace change says when it leaves feature choices out", () => {
  const lost = "Feature choices were not applied. Choose them again.";
  for (const [fields, note] of [
    [{ features: ["late"] }, true],
    [{ features: [], defaults: false }, true],
    [{ features: [] }, false],
    // The row's arrow sends what the entry has.
    [{ features: ["std"], defaults: true }, false],
  ]) {
    for (const quick of [true, false]) {
      const { ctx, $, reply, change } = oneClick();
      const dep = { shared: true, features: ["std"], defaults: true };
      change(dep, "2.0.0", fields);
      reply({ error: "refused", sharedRequirement: true });
      reply({ preview: "diff", token: "a", quick });
      if (!quick) ctx.reviewMessage("review:apply:a");
      reply({ diff: "d", error: null, moves: "Also moves time.", undo: "" });
      const text =
        (quick ? "time updated to 2.0.0" : "Changes applied") +
        ". Also moves time.";
      assert.equal($("lastText").textContent, note ? text + " " + lost : text);
    }
  }
});

test("a member's own entry is never turned into a workspace change", () => {
  const { $, reply, change, ops } = oneClick();
  change({ shared: false }, "2.0.0");
  reply({ error: "refused", sharedRequirement: true });
  assert.deepEqual(ops(), ["preview"]);
  assert.match($("status").textContent, /refused/);
});

test("the workspace button says Update or Downgrade, not a lockfile change", () => {
  const { ctx, $ } = renderPanel();
  ctx.WORKSPACE = $("scope").value = ":workspace";
  $("features").querySelectorAll = $("members").querySelectorAll = () => [];
  $("installed").classList = { toggle() {} };
  $("kind").value = "normal";
  const label = (version) => {
    $("version").value = version;
    runInNewContext(
      'showSourceIcon = filterFlags = () => {}; versions = [{}]; selection={name:"time",key:"time",refs:[{version:"1.2.0", req:"^1", inheritors:["a"]}]}; controls()',
      ctx,
    );
    return $("primary").textContent;
  };
  assert.equal(label("2.0.0"), "Update");
  assert.equal(label("1.0.0"), "Downgrade");
  assert.equal(label("1.2.0"), "Update");
});

test("a reason after moved members ends each sentence once", () => {
  const { $, reply, change } = oneClick();
  change();
  reply({ preview: "diff", token: "a", quick: true });
  reply({
    diff: "d",
    error: null,
    moves: "Also moves time to 1.1.0 in b.",
    undo: "Undo is not offered: it could not be saved.",
  });
  assert.equal(
    $("lastText").textContent,
    "time updated to 1.1.0. Also moves time to 1.1.0 in b. Undo is not offered: it could not be saved.",
  );
});

test("a change that changed no file says so, without Undo", () => {
  const { $, reply, change } = oneClick();
  change();
  reply({ preview: "diff", token: "a", quick: true });
  reply({
    diff: "d",
    error: null,
    moves: "",
    undo: "",
    unchanged: true,
  });
  assert.equal($("lastText").textContent, "Nothing changed");
  assert.equal($("undo").hidden, true);
});

test("the Undo button and its text follow the workspace reply", () => {
  const known = "Nothing changed. Last change: Update time · 1.1.0";
  const unknown = "Nothing changed. You can still undo the last applied change.";
  const still = "You can still undo the last applied change.";
  const workspace = (canUndo) => ({ members: {}, deps: [], canUndo });
  const nothing = { diff: "d", error: null, moves: "", undo: "", unchanged: true };
  const start = () => {
    const page = oneClick();
    const apply = (result, title = "Update time · 1.1.0") => {
      page.change();
      page.reply({ preview: "diff", token: "a", quick: true, title });
      page.reply({ diff: "d", error: null, moves: "", undo: "", ...result });
    };
    const shows = (text, button) => {
      assert.equal(page.$("lastText").textContent, text);
      assert.equal(page.$("lastChange").hidden, !text);
      assert.equal(page.$("undo").hidden, !button);
    };
    return { ...page, apply, shows };
  };

  let page = start();
  page.reply(workspace(false));
  page.shows("", false);
  page.reply(workspace(true));
  page.shows(still, true);
  page.apply(nothing);
  page.reply(workspace(true));
  page.shows(unknown, true);

  page = start();
  page.apply({});
  page.reply(workspace(true));
  page.shows("time updated to 1.1.0", true);
  page.apply(nothing, "Update other · 2.0.0");
  page.reply(workspace(true));
  page.shows(known, true);
  // Edited by hand since: the button goes, and so does what it would undo.
  page.reply(workspace(false));
  page.shows("Nothing changed", false);

  page = start();
  page.apply({});
  page.reply(workspace(false));
  page.shows("time updated to 1.1.0", false);
  page.reply({ diff: "d", undone: true });
  page.reply(workspace(false));
  page.shows("", false);
  // Undone here, then changed elsewhere: the title from before is no longer the last.
  page.apply(nothing);
  page.reply(workspace(true));
  page.shows(unknown, true);

  page = start();
  page.apply({}, "Remove time?");
  page.apply(nothing);
  page.reply(workspace(true));
  page.shows("Nothing changed. Last change: Remove time", true);
});

test("a failed change does not become the last one", () => {
  const { $, reply, change } = oneClick();
  const preview = { preview: "diff", token: "a", quick: true };
  const workspace = { members: {}, deps: [], canUndo: true };
  change();
  reply({ ...preview, title: "Update time · 1.1.0" });
  reply({ diff: "d", error: null, moves: "", undo: "" });
  change({}, "1.2.0");
  reply({ ...preview, title: "Update time · 1.2.0" });
  reply({ diff: "d", error: "resolver said no", moves: "", undo: "x" });
  reply(workspace);
  change({}, "1.3.0");
  reply({ ...preview, title: "Update time · 1.3.0" });
  reply({ diff: "d", error: null, moves: "", undo: "", unchanged: true });
  reply(workspace);
  assert.equal(
    $("lastText").textContent,
    "Nothing changed. Last change: Update time · 1.1.0",
  );
});

test("only Available omits the group count for empty and populated lists", () => {
  const { ctx } = renderPanel();
  for (const rows of [[], [{ name: "serde" }]]) {
    for (const label of [
      "Available",
      "Installed",
      "Workspace dependencies",
      "Transitive",
    ]) {
      const heading = ctx.group(label, rows, "").children[0].children[0];
      assert.equal(heading.children[0], label);
      if (label === "Available") assert.equal(heading.children.length, 1);
      else assert.equal(heading.children[1].textContent, rows.length);
    }
  }
});

test("optional header and Info links follow each selection independently", () => {
  const { ctx, $, sent } = renderPanel();
  runInNewContext('selection={name:"serde"};', ctx);
  const docs = "https://docs.rs/serde";
  const homepage = "https://example.org/";
  const repository = "https://example.org/repo";
  for (const [fields, labels, urls] of [
    [
      { docs, homepage, repository },
      ["Docs", "Homepage", "Repository"],
      [docs, homepage, repository],
    ],
    [
      { docs, homepage: null, repository },
      ["Docs", "Repository"],
      [docs, repository],
    ],
    [{ homepage, repository: "javascript:alert(1)" }, ["Homepage"], [homepage]],
    [
      { homepage: "file:///temp", repository: "https://user@example.org" },
      [],
      [],
    ],
    [{}, [], []],
  ]) {
    ctx.metadata(fields);
    const header = $("crateLinks");
    assert.equal(header.hidden, !urls.length);
    assert.deepEqual(
      header.children.map((a) => a.textContent),
      labels,
    );
    assert.equal(sent.length, 0);
    for (const [index, url] of urls.entries()) {
      const info = $("info").children[2 * index + 1].children[0];
      assert.equal(info.textContent, url);
      for (const link of [header.children[index], info]) {
        assert.equal(link.href, url);
        link.onclick({ preventDefault() {} });
        assert.equal(sent.shift(), "docs:" + url);
      }
    }
  }
});

test("header and Info open the current documentation only on click", () => {
  const { ctx, $, sent } = renderPanel();
  runInNewContext('selection={name:"serde"};', ctx);
  const url = "https://docs.rs/serde";
  ctx.metadata({ docs: url });
  const header = $("crateLinks").children[0],
    info = $("info").children[1].children[0];
  assert.equal(header?.textContent, "Docs");
  assert.equal(info?.textContent, url);
  assert.equal(sent.length, 0);
  for (const link of [header, info]) {
    assert.equal(link.tag, "a");
    assert.equal(link.href, url);
    let prevented = false;
    link.onclick({
      preventDefault() {
        prevented = true;
      },
    });
    assert.ok(prevented);
  }
  assert.deepEqual(sent, ["docs:" + url, "docs:" + url]);
  for (const invalid of [
    undefined,
    "javascript:alert(1)",
    "https://user@example.org",
    "/local",
    "https://",
  ]) {
    ctx.metadata({ docs: invalid });
    assert.equal($("crateLinks").children.length, 0);
    assert.equal($("info").children[0].textContent, "Crate");
  }
});

function detailsPanel() {
  const { ctx, $, sent } = renderPanel();
  $("scope").value = ":workspace";
  $("installed").classList = { toggle() {} };
  $("filter").value = "";
  ctx.list = () => {};
  const popup = $("versionList");
  popup.showPopover = () => popup.onbeforetoggle({ newState: "open" });
  popup.hidePopover = () => popup.onbeforetoggle({ newState: "closed" });
  $("version").focus = () => {};
  ctx.request = (op, fields) => {
    sent.push({ op, ...fields });
    ctx.report({ busy: op });
  };
  const row = { name: "sample", version: "1" };
  const finish = (msg) => {
    ctx.report(msg);
    ctx.report({ done: true });
  };
  ctx.choose(row);
  assert.equal(sent[0].versionsOnly ?? false, false);
  finish({
    details: {
      name: row.name,
      description: "Cached",
      docs: "https://docs.rs/sample",
      versions: [{ version: "1", license: "MIT", features: ["std"] }],
    },
  });
  return { ctx, $, sent, row, finish };
}

function changingPanel() {
  const page = detailsPanel();
  const { ctx, $, sent, finish } = page;
  ctx.setTimeout = ctx.clearTimeout = () => {};
  ctx.options = () => {};
  $("scope").value = "";
  const row = (name, version = "1.0.0") => {
    const dep = { name, key: name, version, member: "app", kind: "normal", features: [] };
    return { ...dep, registry: false, refs: [{ ...dep, registry: false }] };
  };
  const workspace = (version) => ({
    members: { app: "app/Cargo.toml" },
    deps: ["sun", "tide"].flatMap((name) => row(name, version).refs),
    workspaceDeps: [],
    transitive: [],
    audit: {},
  });
  const start = (quick = true) => {
    ctx.previewDependency(row("sun"), row("sun").refs[0], false, {
      destination: "member",
      members: ["app"],
      version: "1.1.0",
    });
    finish({ preview: "diff", token: "a", quick });
    if (!quick) ctx.reviewMessage("review:apply:a");
    assert.equal(sent.at(-1).op, "apply");
  };
  const applied = { diff: "the diff", error: null, moves: "", undo: "" };
  const selected = () => {
    const get = "selection && [selection.name, selection.refs[0].version].join(' ')";
    return runInNewContext(get, ctx);
  };
  return { ...page, row, workspace, start, applied, selected };
}

test("the reload after a change keeps what was picked meanwhile", () => {
  for (const [pick, expected] of [
    [() => {}, "sun 1.1.0"],
    [({ ctx, row }) => ctx.choose(row("tide")), "tide 1.0.0"],
    [({ $ }) => $("scope").onchange(), null],
    [({ $ }) => $("query").oninput({ isComposing: true }), null],
    // Text that leaves the selection alone is not a pick.
    [({ $ }) => $("filter").oninput(), "sun 1.1.0"],
  ]) {
    const page = changingPanel();
    page.ctx.choose(page.row("sun"));
    page.start();
    page.finish(page.applied);
    assert.equal(page.sent.at(-1).op, "workspace");
    pick(page);
    page.finish(page.workspace("1.1.0"));
    assert.equal(page.selected(), expected, String(pick));
  }
});

test("the diff of an earlier change goes with the next one", () => {
  const reviewed = () => {
    const page = changingPanel();
    page.start(false);
    page.finish(page.applied);
    page.finish(page.workspace("1.1.0"));
    assert.equal(page.$("diff").hidden, false);
    assert.equal(page.$("empty").hidden, true);
    return page;
  };
  for (const next of [
    ({ finish }) => finish({ diff: "Restored", undone: true }),
    ({ start, finish, applied }) => {
      start();
      finish(applied);
    },
  ]) {
    const page = reviewed();
    next(page);
    assert.equal(page.$("diff").hidden, true, String(next));
    assert.equal(page.$("empty").hidden, false, String(next));
  }
  const { $, start, finish, applied } = reviewed();
  start();
  finish({ ...applied, diff: "what failed", error: "resolver said no" });
  assert.equal($("diff").hidden, false);
  assert.equal($("diff").textContent, "what failed");
});

test("hiding an earlier diff leaves the selected crate on screen", () => {
  const { ctx, $, row, start, finish, applied } = changingPanel();
  ctx.choose(row("sun"));
  start();
  finish(applied);
  assert.equal($("details").hidden, false);
  assert.equal($("empty").hidden, true);
});

test("version labels include UTC dates without changing Cargo values", () => {
  const { ctx, $, sent } = detailsPanel();
  ctx.showVersions(
    {
      versions: [
        { version: "0.5.2", publishedAt: "2026-12-07T06:04:29.892185Z" },
        { version: "0.5.1", publishedAt: "2026-03-19T23:30:00-05:00" },
        { version: "0.5.0" },
        { version: "0.4.0", publishedAt: "invalid" },
      ],
    },
    "0.5.1",
  );
  const labels = (element) => element.children.map((node) => node.textContent);
  assert.deepEqual(labels($("version")), ["0.5.1", "(2026-03-20)"]);
  assert.equal($("version").children[1].className, "versionDate");
  assert.deepEqual($("versionList").children.map(labels), [
    ["0.5.2", "(2026-12-07)"],
    ["0.5.1", "(2026-03-20)"],
    ["0.5.0"],
    ["0.4.0"],
  ]);
  assert.equal($("version").value, "0.5.1");
  ctx.preview(false);
  assert.equal(sent.at(-1).version, "0.5.1");
});

test("typing a version prefix navigates long lists without committing until Enter", () => {
  const { ctx, $ } = detailsPanel();
  ctx.showVersions(
    {
      versions: ["1.20", "1.11", "1.10"].map((version) => ({
        version,
        features: [],
      })),
    },
    "1.20",
  );
  const picker = $("version");
  for (const key of "1.11")
    picker.onkeydown({ key, timeStamp: 100, preventDefault() {} });
  assert.equal(picker.value, "1.20");
  assert.equal(picker["aria-activedescendant"], "version-1");
  picker.onkeydown({ key: "Enter", preventDefault() {} });
  assert.equal(picker.value, "1.11");
});

test("version picker separates keyboard navigation from selection and supports clicking", () => {
  const { ctx, $ } = detailsPanel();
  const picker = $("version"),
    popup = $("versionList");
  const entries = ["2", "1", "0"].map((version) => ({ version, features: [] }));
  ctx.showVersions({ versions: entries }, "1");
  const key = (key) => picker.onkeydown({ key, preventDefault() {} });
  key("ArrowDown");
  key("End");
  assert.equal(picker.value, "1");
  key("Escape");
  assert.equal(picker["aria-expanded"], "false");
  assert.equal(picker.value, "1");
  key("ArrowUp");
  key("Home");
  key("Enter");
  assert.equal(picker.value, "2");
  assert.equal($("versionList").children[0]["aria-selected"], "true");
  key("ArrowDown");
  popup.children[2].onclick();
  assert.equal(picker.value, "0");
  assert.equal(picker["aria-expanded"], "false");
});

test("reopening shows cached tabs during a versions-only refresh", () => {
  const { ctx, $, sent, row, finish } = detailsPanel();
  ctx.choose(row);
  assert.equal($("description").textContent, "Cached");
  assert.equal($("available").children[0].children[0].value, "std");
  assert.equal($("license").textContent, "MIT");
  assert.equal(sent[1].versionsOnly, true);
  assert.equal($("version").disabled, true);
  assert.equal($("featureBox").disabled, true);
  $("filter").value = "st";
  ctx.showTab($("tabInfo"));
  ctx.showTab = () => assert.fail("changed tabs during refresh");
  finish({
    details: {
      name: row.name,
      versions: [{ version: "2", features: ["stream"] }],
    },
  });
  assert.equal($("version").value, "2");
  assert.equal($("version").disabled, false);
  assert.equal($("primary").disabled, false);
  assert.equal($("filter").value, "st");
  assert.equal($("description").textContent, "Cached");
  assert.equal($("crateLinks").children.length, 1);
});

test("failed refresh keeps cached details read-only until retry", () => {
  const { ctx, $, row, finish } = detailsPanel();
  ctx.choose(row);
  finish({ error: "Offline" });
  assert.equal($("description").textContent, "Cached");
  assert.match($("status").textContent, /Offline/);
  assert.equal($("version").disabled, true);
  assert.equal($("primary").disabled, true);
  ctx.choose(row);
  finish({
    details: { name: row.name, versions: [{ version: "1", features: [] }] },
  });
  assert.equal($("version").disabled, false);
  assert.doesNotMatch($("status").textContent, /Offline/);
});

test("late registry responses cannot replace same-name local metadata", () => {
  const { ctx, $, row, sent, finish } = detailsPanel();
  ctx.choose(row);
  ctx.choose({ ...row, registry: false, description: "Local" });
  finish({ details: { name: row.name, versions: [] } });
  assert.equal($("description").textContent, "Local");
  assert.equal(sent.length, 2);
});

test("newly installed version takes precedence over the cached list", () => {
  const { ctx, $, row, finish } = detailsPanel();
  ctx.choose({
    ...row,
    refs: [{ version: "2", features: [], inheritors: [] }],
  });
  finish({
    details: {
      name: row.name,
      versions: [
        { version: "2", features: [] },
        { version: "1", features: [] },
      ],
    },
  });
  assert.equal($("version").value, "2");
  assert.equal($("primary").disabled, true);
});

test("committing composed text starts one debounced search for moon", () => {
  const { $, type, flush, sent } = panel();
  type("moon", true);
  flush();
  assert.deepEqual(sent, []);
  $("query").dispatchEvent(new Event("compositionend"));
  flush();
  assert.deepEqual(sent, [["search", "moon"]]);
});

test("Available shows search progress, errors, retry and the registry results", () => {
  const { ctx, $, sent } = renderPanel();
  $("scope").value = ":workspace";
  $("query").value = "moon";
  $("list").scrollTop = 300;
  ctx.request = (op, fields) => {
    sent.push(fields.query);
    ctx.report({ busy: op });
  };
  ctx.clearTimeout = () => {};
  let timer;
  ctx.setTimeout = (fn) => {
    timer = fn;
  };
  const available = () => $("list").children[1];
  $("query").oninput({});
  timer();
  assert.match(available().children[1].textContent, /Searching/);
  ctx.report({ error: "Offline" });
  ctx.report({ done: true });
  assert.match(available().children[1].textContent, /Offline/);
  available().children[2].onclick();
  assert.deepEqual(sent, ["moon", "moon"]);
  ctx.report({ results: [{ name: "moon" }, { name: "ricemath-sky" }] });
  ctx.report({ done: true });
  assert.equal($("list").scrollTop, 0);
  assert.equal(available().open, true);
  assert.equal(available().children[1].dataset.name, "moon");
  assert.equal(available().children.length, 2);
  $("query").value = "xyz";
  $("query").oninput({});
  timer();
  ctx.report({ results: [] });
  ctx.report({ done: true });
  assert.match(available().children[1].textContent, /No results/);
});

test("category pills immediately search the slug and clear on the next selection", () => {
  const { ctx, $, sent } = renderPanel();
  ctx.clearTimeout = () => {};
  ctx.request = (op, fields) => sent.push({ op, ...fields });
  $("query").focus = () => {};
  $("query").value = "";
  $("scope").value = ":workspace";
  runInNewContext('selection={name:"demo"}', ctx);
  const slug = "development-tools::cargo-plugins";
  ctx.metadata({ categories: [slug] });
  const pill = $("categories").children[0];
  assert.equal(pill.textContent, slug);
  pill.onclick();
  assert.equal($("query").value, "category:" + slug);
  assert.equal(sent[0].op, "search");
  assert.deepEqual(Array.from(sent[0].categories), [slug]);
  $("query").value = "cargo keyword:cli";
  pill.onclick();
  pill.onclick();
  assert.equal($("query").value, "cargo keyword:cli category:" + slug);
  assert.equal(sent[1].query, "cargo");
  assert.deepEqual(Array.from(sent[1].keywords), ["cli"]);
  runInNewContext('selection={name:"local"}', ctx);
  ctx.metadata({});
  assert.equal($("categories").hidden, true);
  assert.equal($("categories").children.length, 0);
});

test("typed filters debounce, wait for a value and keep the original query for response matching", () => {
  const { type, flush, sent, report, results } = panel();
  type("keyword:");
  flush();
  assert.deepEqual(sent, []);
  type("keyword:emb");
  type("keyword:embedded");
  assert.deepEqual(sent, []);
  flush();
  assert.deepEqual(sent, [["search", ""]]);
  report({ results: [{ name: "example" }] });
  report({ done: true });
  assert.equal(results(), 1);
  type("name:moon");
  flush();
  assert.deepEqual(sent.at(-1), ["search", "moon"]);
});

test("combined filters work in either order and deduplicate terms", () => {
  const { ctx } = renderPanel();
  const category = "development-tools::cargo-plugins";
  for (const query of [
    "category:" +
      category +
      " name:Cargo keyword:c++ keyword:build category:embedded tools",
    "cargo tools category:embedded keyword:build category:" +
      category +
      " keyword:c++ keyword:C++ category:embedded",
  ]) {
    const fields = ctx.searchFilter(query);
    assert.equal(fields.query, "cargo tools");
    assert.deepEqual(Array.from(fields.keywords).sort(), ["build", "c++"]);
    assert.deepEqual(Array.from(fields.categories).sort(), [
      category,
      "embedded",
    ]);
  }
});

test("incomplete filters never submit a partial search", () => {
  const { type, flush, sent } = panel();
  for (const input of [
    "moon keyword:",
    "category: keyword:async",
    "category:embedded name:",
  ]) {
    type(input);
    flush();
  }
  assert.deepEqual(sent, []);
});

function scrollingPanel(query) {
  const { ctx, $, sent } = renderPanel();
  $("scope").value = ":workspace";
  $("query").value = query;
  const pane = $("list");
  pane.clientHeight = 200;
  pane.getBoundingClientRect = () => ({ top: 0, bottom: 200 });
  ctx.clearTimeout = () => {};
  ctx.request = (op, fields) => {
    sent.push(fields);
    ctx.report({ busy: op });
  };
  const finish = (msg) => {
    ctx.report(msg);
    ctx.report({ done: true });
  };
  const available = () => pane.children[1];
  ctx.searchCrates();
  return { ctx, $, sent, finish, available };
}

test("scroll loads each cursor once, retries failed pages and ignores stale pages", () => {
  const { ctx, $, sent, finish, available } = scrollingPanel(
    "category:embedded moon",
  );
  const scroll = (bottom) => {
    available().getBoundingClientRect = () => ({ bottom });
    ctx.updateAvailable();
  };
  finish({ results: [{ name: "moon" }], nextCursor: "a" });
  scroll(1000);
  assert.equal(sent.length, 1);
  scroll(230);
  scroll(220);
  assert.equal(sent.length, 2);
  assert.equal(sent[1].cursor, "a");
  assert.equal(sent[1].categories[0], "embedded");
  finish({ error: "Offline" });
  assert.equal(available().children[1].dataset.name, "moon");
  available().children.at(-1).onclick();
  assert.equal(sent[2].cursor, "a");
  finish({ results: [{ name: "moon" }, { name: "moons" }], nextCursor: "b" });
  assert.deepEqual(
    available()
      .children.filter((c) => c.dataset.name)
      .map((c) => c.dataset.name),
    ["moon", "moons"],
  );
  scroll(200);
  assert.equal(sent[3].cursor, "b");
  $("query").value = "other";
  ctx.searchCrates();
  finish({ results: [{ name: "moon3" }], nextCursor: "c" });
  assert.equal(sent[4].cursor, undefined);
  finish({ results: [{ name: "other" }] });
  scroll(100);
  assert.equal(sent.length, 5);
  assert.equal(available().children[1].dataset.name, "other");
});

test("only a pending next page shows three decorative rows after existing crates", () => {
  const { ctx, $, finish, available } = scrollingPanel("moon");
  const skeletons = () =>
    available().children.filter((c) => c.className === "pageSkeleton");
  ctx.list();
  assert.equal(skeletons().length, 0);
  finish({ results: [{ name: "moon" }], nextCursor: "a" });
  const row = available().children[1];
  assert.equal(skeletons().length, 0);
  ctx.loadMore();
  assert.equal(available().children[1], row);
  assert.equal(skeletons().length, 1);
  assert.equal(skeletons()[0].children.length, 3);
  assert.equal(skeletons()[0]["aria-hidden"], "true");
  assert.equal(available()["aria-busy"], "true");
  ctx.list();
  assert.equal(skeletons().length, 1);
  finish({ error: "Offline" });
  assert.equal(skeletons().length, 0);
  available().children.at(-1).onclick();
  assert.equal(skeletons().length, 1);
  finish({ results: [{ name: "moons" }], nextCursor: "b" });
  assert.equal(skeletons().length, 0);
  ctx.loadMore();
  $("query").value = "other";
  ctx.scheduleSearch({ isComposing: true });
  assert.equal(skeletons().length, 0);
  finish({ results: [{ name: "moon3" }] });
  assert.equal(skeletons().length, 0);
});

test("a large Available group renders a bounded window around the viewport", () => {
  const { ctx } = renderPanel();
  const rows = Array.from({ length: 5000 }, (_, i) => ({ name: "crate-" + i }));
  const box = ctx.group("Available", rows, "");
  assert.ok(box.children.length < 50);
  const [start, end] = ctx.visibleRange(rows.length, 32000, 320, 32);
  assert.ok(start <= 1000 && end >= 1010 && end - start < 40);
  assert.equal(ctx.visibleRange(rows.length, 159680, 320, 32)[1], 5000);
});

test("filtered pages skip empty batches and stop automatic requests after three misses", () => {
  const { ctx, sent, finish, available } = scrollingPanel("moon");
  for (let i = 0; i < 5; i++) {
    finish({
      results: i === 1 ? [{ name: "moon" }] : [],
      nextCursor: String(i + 1),
    });
    const box = available();
    box.getBoundingClientRect = () => ({ bottom: 120 });
    box.open = false;
    ctx.updateAvailable();
    assert.equal(sent.length, i + 1);
    box.open = true;
    ctx.updateAvailable();
  }
  assert.equal(sent.length, 5);
  available().children.at(-1).onclick();
  assert.equal(sent.at(-1).cursor, "5");
});

test("download totals survive cache refresh and selected counts track the version", () => {
  const { ctx, $, finish } = detailsPanel();
  const row = { name: "moon", version: "1.0.0" };
  ctx.choose(row);
  const versions = [
    { version: "1.0.0", features: [], downloads: 78433 },
    { version: "0.9.0", features: [], downloads: 0 },
  ];
  finish({ details: { ...row, downloads: 7518459, versions } });
  assert.equal($("downloadCount").textContent, "7.52M");
  assert.equal($("totalDownloads").textContent, "7,518,459");
  assert.equal($("versionDownloads").textContent, "78,433");
  $("versionList").children[1].click();
  assert.equal($("versionDownloads").textContent, "0");
  assert.match($("versionDownloadsLabel").textContent, /0\.9\.0/);
  ctx.choose(row);
  finish({
    details: {
      name: row.name,
      versions: [{ ...versions[0], downloads: 80000 }],
    },
  });
  assert.equal($("versionDownloads").textContent, "80,000");
  assert.equal($("totalDownloads").textContent, "7,518,459");
  ctx.choose({ name: "local", registry: false });
  assert.equal($("downloadLine").hidden, true);
  assert.equal($("downloadInfo").hidden, true);
});

test("Info keeps declared authors separate from publishers across versions and sources", () => {
  const { ctx, $, finish } = detailsPanel();
  runInNewContext(
    'data.authors = {"registry:moon@1.0.0":["Alice","Bob"],"local:moon@1.0.0":["Local team"]}',
    ctx,
  );
  const row = { name: "moon", version: "1.0.0" };
  ctx.choose(row);
  const versions = [
    { version: "1.0.0", features: [], publishedBy: "@release-bot" },
    { version: "0.9.0", features: [] },
  ];
  finish({ details: { ...row, versions } });
  assert.equal($("authors").textContent, "Alice, Bob");
  assert.equal($("publishedBy").textContent, "@release-bot");
  $("versionList").children[1].click();
  assert.equal($("authorsLabel").hidden, true);
  assert.equal($("publishedByLabel").hidden, true);
  assert.equal($("publishedBy").textContent, "");
  ctx.choose({ ...row, registry: false });
  assert.equal($("authors").textContent, "Local team");
  assert.equal($("publishedBy").hidden, true);
  ctx.choose({ name: "unknown", registry: false });
  assert.equal($("authors").hidden, true);
});

test("crate rows keep publisher attribution in Info only", () => {
  const { ctx, finish } = detailsPanel();
  const row = { name: "moon", version: "1.0.0" };
  ctx.choose(row);
  finish({
    details: {
      ...row,
      versions: [
        {
          ...row,
          features: [],
          publishedBy: "@alice",
          publisherLogin: "alice",
        },
      ],
    },
  });
  const cached = ctx.crateItem(row);
  assert.equal(cached.children[0].children.length, 0);
  const fresh = ctx.crateItem({ name: "sun", version: "2.0.0" });
  assert.equal(fresh.dataset.publisherKey, undefined);
});

test("cooldown preserves the current version and disables batch updates", () => {
  const { ctx, $ } = detailsPanel();
  runInNewContext(
    'data.cooldown="7 days"; selection={name:"sample",refs:[{name:"sample",registry:true,version:"2.0.0"}]}',
    ctx,
  );
  ctx.showVersions(
    {
      versions: [
        { version: "3.0.0", excluded: true },
        { version: "2.0.0", excluded: true },
        { version: "1.0.0" },
      ],
    },
    "3.0.0",
  );
  assert.equal($("versionList").children.length, 2);
  assert.equal($("version").value, "2.0.0");
  const group = ctx.group("Installed", [], "", ["sample@2.0.0"]);
  assert.equal(group.children[0].children[1].disabled, true);
});

test("unchecked latest versions stay hidden until a matching fallback arrives", () => {
  const { ctx } = panel();
  runInNewContext(
    'results=[{name:"demo",version:"3.0.0",checkDate:true}]; updates=[{name:"demo",version:"1.0.0",latest:"3.0.0",checkDate:true}]',
    ctx,
  );
  assert.equal(ctx.checkedRows(runInNewContext("results", ctx)).length, 0);
  ctx.report({
    eligible: {
      name: "demo",
      version: "2.0.0",
      stable: "2.0.0",
      newerThan: ["1.0.0"],
    },
  });
  assert.equal(runInNewContext("results[0].version", ctx), "2.0.0");
  assert.equal(runInNewContext("updates[0].latest", ctx), "2.0.0");
});

test("release date checks leave row actions enabled and yield to queued searches", () => {
  const { ctx, sent, report } = panel();
  runInNewContext(
    'data.cooldown="7 days"; resultsQuery=""; results=[{name:"demo",version:"3.0.0",checkDate:true}]',
    ctx,
  );
  ctx.$("query").value = "";
  ctx.checkDates();
  assert.equal(sent[0][0], "eligible");
  assert.equal(ctx.rowActionsLocked(), false);
  ctx.enqueue("search", { query: "moon" });
  assert.equal(sent.length, 1);
  report({
    eligible: { name: "demo", version: null, stable: null, newerThan: [] },
  });
  report({ done: true });
  assert.equal(sent[1][0], "search");
  assert.equal(runInNewContext("results.length", ctx), 0);
});

test("workspace list shows the resolved release and keeps all locked versions outside cooldown", () => {
  const { ctx, $ } = detailsPanel();
  $("scope").value = ":workspace";
  const row = {
    name: "demo",
    key: "demo",
    refs: [
      {
        name: "demo",
        registry: true,
        req: "^2",
        version: "2.1.0, 2.2.0",
        shared: true,
      },
    ],
  };
  ctx.row = row;
  runInNewContext('data.cooldown="7 days"; selection=row', ctx);
  const item = ctx.crateItem(row).children[0];
  assert.equal(item.children.at(-1).textContent, "2.1.0, 2.2.0");
  ctx.showVersions(
    {
      versions: ["3.0.0", "2.2.0", "2.1.0"].map((version) => ({
        version,
        excluded: true,
      })),
    },
    "3.0.0",
  );
  assert.equal($("versionList").children.length, 2);
  assert.equal($("version").value, "2.2.0");
});

test("offline audit flags only exact installed registry releases", () => {
  const { ctx } = renderPanel();
  runInNewContext(
    'data.audit={"time@1.0.0":["RUSTSEC-2020-0071 · advisory"]}',
    ctx,
  );
  const row = {
    name: "time",
    parents: ["parent"],
    registry: true,
    version: "1.0.0",
  };
  const hit = ctx.crateItem(row);
  assert.match(hit.title, /RUSTSEC-2020-0071/);
  assert.ok(hit.children.some((child) => child.textContent === "!"));
  for (const other of [
    { ...row, registry: false },
    { ...row, version: "2.0.0" },
    { name: "time", version: "1.0.0" },
  ])
    assert.doesNotMatch(ctx.crateItem(other).title, /RUSTSEC/);
});

test("age lookup runs without a cooldown and leaves the existing update visible", () => {
  const { ctx, sent, report } = panel();
  runInNewContext(
    'updates=[{name:"demo",version:"1.0.0",latest:"2.0.0"}]',
    ctx,
  );
  ctx.checkDates();
  assert.equal(sent[0]?.[0], "eligible");
  report({
    eligible: { name: "demo", dates: { "1.0.0": "2020-04-01T00:00:00Z" } },
  });
  assert.equal(
    runInNewContext("updates[0].installedAt", ctx),
    "2020-04-01T00:00:00Z",
  );
  assert.equal(runInNewContext("updates[0].latest", ctx), "2.0.0");
});
