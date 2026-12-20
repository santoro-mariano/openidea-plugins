import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { test } from "node:test";

test("partial messages, idle polling and process failures", () => {
  let receive;
  const sent = [],
    events = [],
    timers = [];
  const ctx = {
    openidea: {
      onMessage(fn) {
        receive = fn;
      },
      postMessage(text) {
        sent.push(text);
      },
    },
    setTimeout(fn) {
      timers.push(fn);
    },
    report(event) {
      events.push(JSON.stringify(event));
    },
  };
  const src = readFileSync(new URL("bridge.js", import.meta.url), "utf8");
  runInNewContext(src + '\nconnectPanel(report); request("scan");', ctx);
  assert.equal(sent.shift(), '{"op":"scan"}');
  receive('>{"log":"hi');
  timers.shift()();
  assert.equal(sent.shift(), "poll");
  receive('>!"}\n{"done":true}\n');
  assert.ok(events.includes('{"log":"hi!"}'));
  assert.equal(timers.length, 0);
  runInNewContext('request("scan")', ctx);
  receive("!denied");
  assert.ok(events.includes('{"error":"denied"}'));
});

test("the top toolbar reserves OpenIDEA's corner without padding nested headers", () => {
  const css = readFileSync(new URL("panel.css", import.meta.url), "utf8");
  const toolbar = css.match(/body\s*>\s*header\s*\{([^}]+)\}/)?.[1] ?? "";
  assert.match(
    toolbar,
    /padding-right:[^;]*var\(--openidea-corner-inset-width/,
  );
  assert.match(toolbar, /min-height:[^;]*var\(--openidea-corner-inset-height/);
});

test("both toolbars provide an accessible icon-only Refresh button", () => {
  for (const plugin of ["electronics", "crates"]) {
    const html = readFileSync(
      new URL("../../plugins/" + plugin + "/web/index.html", import.meta.url),
      "utf8",
    );
    const button =
      html.match(/<button[^>]*id="refresh"[^>]*>[\s\S]*?<\/button>/)?.[0] ?? "";
    assert.match(button, /aria-label="Refresh"/);
    assert.match(button, /title="Refresh"/);
    assert.match(button, /<svg[^>]*aria-hidden="true"/);
    assert.equal(button.replace(/<[^>]+>/g, "").trim(), "");
  }
});
test("dropdowns use shared, vertically centered styling", () => {
  const css = readFileSync(new URL("panel.css", import.meta.url), "utf8");
  const select =
    css.match(/^select\s*\{[^}]*appearance:\s*none;[^}]*\}/m)?.[0] ?? "";
  assert.match(select, /padding-block:\s*0;/);
  assert.match(select, /line-height:\s*calc\(var\(--select-height\) - 2px\)/);
});

test("Crates centers its first toolbar row on the OpenIDEA desktop corner actions", () => {
  const css = readFileSync(
    new URL("../../plugins/crates/web/catalog.css", import.meta.url),
    "utf8",
  );
  const toolbar = css.match(/body\s*>\s*header\s*\{([^}]+)\}/)?.[1] ?? "";
  const top = Number(toolbar.match(/padding-block:\s*(\d+)px/)?.[1]);
  const height = Number(toolbar.match(/--control-height:\s*(\d+)px/)?.[1]);
  assert.equal(top + height / 2, 5 + 20 / 2);
  assert.match(toolbar, /align-content: flex-start/);
});

test("a rejected flash preserves partial serial output and keeps polling", () => {
  let receive;
  const timers = [], events = [], sent = [];
  const ctx = {
    openidea: {
      onMessage(fn) { receive = fn; },
      postMessage(text) { sent.push(text); },
    },
    setTimeout(fn) { timers.push(fn); },
    report(event) { events.push(event); },
  };
  const src = readFileSync(new URL("bridge.js", import.meta.url), "utf8");
  runInNewContext(src + '\nconnectPanel(report);', ctx);
  receive('>{"connected":"/dev/ttyUSB0"}\n{"serial":"part');
  runInNewContext('request("flash")', ctx);
  receive('?{"error":"Invalid runner","done":true}');
  assert.equal(events.at(-2).error, "Invalid runner");
  assert.equal(events.at(-1).done, true);
  timers.shift()();
  assert.equal(sent.at(-1), "poll");
  receive('>ial"}\n');
  assert.equal(events.at(-1).serial, "partial");
});
