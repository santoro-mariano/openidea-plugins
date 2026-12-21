import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
const base = new URL("../../plugins/profiler/web/", import.meta.url);
test("history bounds the live window and retains the session peak", () => {
  const ctx = {};
  runInNewContext(readFileSync(new URL("history.js", base), "utf8"), ctx);
  const h = ctx.historyBuffer();
  for (let i = 0; i <= 3000; i++)
    h.push({ ms: i * 250, rss: i ? 100 : 400, cpu: 0, threads: 2 });
  assert.equal(h.peak, 400);
  assert.equal(h.window(30).length, 121);
  assert.ok(h.window(10000).length <= 1201);
  assert.equal(h.window(30).at(-1).ms, 750000);
});

test("the panel handles split samples, stopping and a completed session", () => {
  let receive;
  const elements = new Map(),
    sent = [],
    timers = [];
  const el = (id) => {
    if (!elements.has(id))
      elements.set(id, {
        value: "",
        hidden: false,
        addEventListener() {},
        setAttribute() {},
        replaceChildren() {},
        add(option) {
          this.value = option.value;
        },
        getContext() {
          return null;
        },
      });
    return elements.get(id);
  };
  const openidea = {
    postMessage(msg) {
      sent.push(msg);
    },
    onMessage(fn) {
      receive = fn;
    },
  };
  const ctx = {
    openidea,
    window: { openidea },
    document: { getElementById: el },
    Option: function (label, value) {
      this.value = value;
    },
    ResizeObserver: class {
      observe() {}
    },
    setTimeout(fn) {
      timers.push(fn);
    },
  };
  for (const file of ["history.js", "app.js"])
    runInNewContext(readFileSync(new URL(file, base), "utf8"), ctx);
  assert.equal(sent.at(-1), "list");
  el("target").value = "Loading targets…";
  receive(JSON.stringify({ setup: "Permission required" }));
  assert.equal(el("start").disabled, true);
  el("refresh").onclick();
  receive(JSON.stringify({ out: '{"targets":["demo:demo"]}\n', done: true }));
  el("start").onclick();
  assert.equal(sent.at(-1), "profile demo:demo");
  receive(JSON.stringify({ out: '{"pid":123}\n{"sam' }));
  receive(
    JSON.stringify({
      out: 'ple":{"ms":250,"rss":2048,"cpu":25,"threads":3}}\n',
    }),
  );
  assert.match(el("rss").textContent, /2.0 MiB/);
  assert.match(el("cpu").textContent, /25/);
  assert.equal(el("threads").textContent, "3");
  el("stop").onclick();
  assert.equal(sent.at(-1), "stop");
  receive(JSON.stringify({ out: '{"stopped":true}\n', done: true }));
  assert.equal(el("start").disabled, false);
  assert.match(el("rss").textContent, /2.0 MiB/);
});

test("short runs use the width of the timeline, long runs slide", () => {
  const ctx = {};
  runInNewContext(readFileSync(new URL("history.js", base), "utf8"), ctx);
  assert.deepEqual([...ctx.timeline(1250, 60)], [0, 2000]);
  assert.deepEqual([...ctx.timeline(75100, 60)], [15100, 75100]);
});
