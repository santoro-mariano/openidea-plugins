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
        select() { this.selected = true; },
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
  receive(JSON.stringify({ setup: "Permission required", platforms: [["linux-x64", "Linux"], ["windows-x64", "Windows"]] }));
  assert.equal(el("start").disabled, true);
  assert.equal(el("platform").value, "");
  assert.equal(el("install").disabled, true);
  const platforms = [
    ["linux-x64", "Linux"], ["macos-arm64", "Apple Silicon"],
    ["macos-x64", "Intel"], ["windows-x64", "Windows"],
  ];
  for (const [id] of platforms) {
    el("platform").value = "";
    receive(JSON.stringify({
      setup: "Permission required", platforms, installed: { [id]: "path-" + id },
    }));
    assert.equal(el("platform").value, id);
    assert.equal(el("path").value, "path-" + id);
    assert.equal(el("install").hidden, true);
    assert.equal(el("verify").hidden, false);
  }
  el("platform").value = "";
  receive(JSON.stringify({ setup: "Permission required", platforms,
    installed: { "macos-arm64": "one", "macos-x64": "two" }, chmod: true }));
  assert.equal(el("platform").value, "");
  assert.equal(el("install").disabled, true);
  el("platform").value = "windows-x64";
  el("platform").onchange();
  assert.doesNotMatch(el("instructions").textContent, /chmod/);
  el("install").onclick();
  assert.equal(sent.at(-1), "install windows-x64");
  receive(JSON.stringify({ helperPath: "C:/helper.exe", platform: "windows-x64" }));
  assert.doesNotMatch(el("instructions").textContent, /chmod/);
  assert.match(el("instructions").textContent, /Choose executable/);
  assert.equal(el("charts").hidden, true);
  el("copyPath").onclick();
  assert.equal(el("path").selected, true);
  el("verify").onclick();
  assert.equal(sent.at(-1), "list");
  receive(JSON.stringify({ out: '{"targets":["demo:demo"]}\n', done: true }));
  assert.equal(el("setup").hidden, false);
  assert.match(el("instructions").textContent, /previous helper/);
  el("verify").onclick();
  receive(JSON.stringify({ out: '{"buildLog":true,"targets":["demo:demo"]}\n', done: true }));
  assert.equal(el("setup").hidden, true);
  assert.equal(el("upgrade").hidden, true);
  el("start").onclick();
  assert.equal(sent.at(-1), "profile demo:demo");
  receive(JSON.stringify({ out: '{"build":"Compiling demo <test>"}\n' }));
  assert.equal(el("build").hidden, false);
  assert.match(el("output").textContent, /Compiling demo <test>/);
  assert.match(el("buildTime").textContent, /0:00/);
  receive(JSON.stringify({ out: '{"pid":123}\n{"sam' }));
  receive(
    JSON.stringify({
      out: 'ple":{"ms":250,"rss":2048,"cpu":25,"threads":3}}\n',
    }),
  );
  assert.match(el("rss").textContent, /2.0 MiB/);
  assert.equal(el("build").hidden, true);
  assert.equal(el("charts").hidden, false);
  assert.match(el("cpu").textContent, /25/);
  assert.equal(el("threads").textContent, "3");
  el("stop").onclick();
  assert.equal(sent.at(-1), "stop");
  receive(JSON.stringify({ out: '{"stopped":true}\n', done: true }));
  assert.equal(el("start").disabled, false);
  el("start").onclick();
  receive(JSON.stringify({ out: '{"build":"error: example fallback"}\n{"error":"Cargo failed"}\n', done:true }));
  assert.equal(el("build").hidden, false);
  assert.match(el("output").textContent, /error: example fallback/);
  assert.equal(el("error").hidden, false);
  assert.match(el("rss").textContent, /2.0 MiB/);
});

test("short runs use the width of the timeline, long runs slide", () => {
  const ctx = {};
  runInNewContext(readFileSync(new URL("history.js", base), "utf8"), ctx);
  assert.deepEqual([...ctx.timeline(1250, 60)], [0, 2000]);
  assert.deepEqual([...ctx.timeline(75100, 60)], [15100, 75100]);
});
