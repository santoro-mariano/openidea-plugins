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
