import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { test } from "node:test";

const web = new URL("../../plugins/electronics/web/", import.meta.url);
test("monitor actions share one toolbar with named icons", () => {
  const html = readFileSync(new URL("index.html", web), "utf8");
  const headers = html.match(/<header\b[^>]*>[\s\S]*?<\/header>/g);
  assert.equal(headers.length, 1);
  for (const id of ["port", "baud", "signal", "refresh"])
    assert.ok(headers[0].includes('id="' + id + '"'));
  for (const id of ["connect", "clear"]) {
    const button =
      headers[0].match(
        new RegExp('<button[^>]*id="' + id + '"[^>]*>[\\s\\S]*?</button>'),
      )?.[0] || "";
    assert.match(button, /aria-label="[^"]+"/);
    assert.match(button, /title="[^"]+"/);
    assert.match(button, /<svg/);
  }
});

test("serial state updates the icon action without replacing the SVG", () => {
  const elements = new Map();
  const $ = (id) => {
    if (!elements.has(id))
      elements.set(id, {
        value: "",
        textContent: "",
        classList: { toggle() {} },
        setAttribute(key, value) {
          this[key] = value;
        },
      });
    return elements.get(id);
  };
  const context = { $, window: {} };
  runInNewContext(readFileSync(new URL("app.js", web), "utf8"), context);
  for (const connected of ["", "/dev/ttyUSB0", ""]) {
    context.report({ connected });
    const button = $("connect");
    assert.equal(button.textContent, "");
    assert.equal(button.title, connected ? "Disconnect" : "Connect");
    assert.equal(button["aria-label"], button.title);
    assert.equal(button.disabled, !connected);
  }
});

test("helper setup is explicit, shows the approval path and closes after a successful scan", () => {
  const elements = new Map();
  const $ = (id) => {
    if (!elements.has(id)) elements.set(id, {
      value: "", textContent: "", classList: { toggle() {} }, setAttribute() {},
    });
    return elements.get(id);
  };
  const sent = [];
  const context = { $, window: {}, request: (op) => sent.push(op), options() {} };
  runInNewContext(readFileSync(new URL("app.js", web), "utf8"), context);
  context.report({ error: "Check that openidea-board-helper is on the project host PATH" });
  context.report({ done: true });
  assert.equal($("helperSetup").hidden, false);
  assert.equal($("upload").hidden, true);
  assert.deepEqual(sent, []);
  $("installHelper").onclick();
  context.report({ helperPath: "/private/openidea-board-helper" });
  context.report({ done: true });
  assert.equal($("helperPath").value, "/private/openidea-board-helper");
  assert.equal($("installHelper").hidden, true);
  $("permissions").onclick();
  $("refresh").onclick();
  assert.deepEqual(sent, ["installHelper", "permissions", "scan"]);
  context.report({ ports: {}, profiles: {}, baud: [115200] });
  context.report({ done: true });
  assert.equal($("helperSetup").hidden, true);
  assert.equal($("upload").hidden, false);
  assert.equal($("status").textContent, "Ready");
});

test("setup keeps project choices visible and drops stale hardware", () => {
  const elements = new Map();
  const $ = (id) => {
    if (!elements.has(id)) elements.set(id, {
      value: "", textContent: "", classList: { toggle() {} }, setAttribute() {},
    });
    return elements.get(id);
  };
  const context = { $, window: {}, options(select, entries) { select.entries = entries; } };
  runInNewContext(readFileSync(new URL("app.js", web), "utf8"), context);
  context.report({ connected: "/dev/ttyUSB0" });
  $("port").value = "/dev/ttyUSB0";
  context.report({ error: "Check that openidea-board-helper is on PATH" });
  context.report({ done: true });
  context.report({ preview: {
    pico: {label: "Pico / Pico 2", tool: "picotool", targets: ["app.uf2"]},
  } });
  assert.equal($("provider").entries[0][1], "Pico / Pico 2 · picotool");
  assert.equal($("target").value, "app.uf2");
  assert.equal($("connect").disabled, true);
  assert.equal($("send").disabled, true);
  assert.equal($("flash").disabled, true);
  const html = readFileSync(new URL("index.html", web), "utf8");
  assert.ok(html.indexOf('id="target"') < html.indexOf('id="upload"'));
});
