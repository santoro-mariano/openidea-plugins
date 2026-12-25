import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const web = new URL("../../plugins/crates/web/", import.meta.url);
const read = (name) => readFileSync(new URL(name, web), "utf8");

export function panelScripts() {
  const tags = read("index.html").matchAll(/<script src="([^"]+)"/g);
  return Array.from(tags, (tag) => tag[1]).filter(
    (name) => !["bridge.js", "catalog.js"].includes(name),
  );
}

export function panelSource() {
  return panelScripts().map(read).join("");
}

export function loadPanel(ctx, names = panelScripts()) {
  for (const name of names) runInNewContext(read(name), ctx);
}
