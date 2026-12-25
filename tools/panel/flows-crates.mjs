// Drives the shipped Crates page in a real browser against crates-sample.js.
// Not part of `make check`: the repository has no npm packages.
// Run it with `make crates-flows PLAYWRIGHT_CORE=<dir> CHROME=<executable>`.
import assert from "node:assert/strict";
import { copyFileSync, cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const { PLAYWRIGHT_CORE, CHROME } = process.env;
if (!PLAYWRIGHT_CORE || !CHROME) {
  console.error("Set PLAYWRIGHT_CORE (the playwright-core folder) and CHROME (a Chrome executable).");
  process.exit(2);
}
const { chromium } = createRequire(import.meta.url)(PLAYWRIGHT_CORE);

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const site = mkdtempSync(join(tmpdir(), "crates-flows-"));
cpSync(here("../../plugins/crates/web"), site, { recursive: true });
for (const name of ["bridge.js", "panel.css", "crates-sample.js"])
  copyFileSync(here(name), join(site, name));
// The sample stands in for window.openidea, so it loads before whatever uses it.
for (const [page, first] of [["index.html", "bridge.js"], ["review.html", "review.js"]]) {
  const file = join(site, page);
  const tag = `<script src="${first}"></script>`;
  const html = readFileSync(file, "utf8");
  assert.ok(html.includes(tag), `${page} no longer loads ${first}`);
  writeFileSync(file, html.replace(tag, `<script src="crates-sample.js"></script>${tag}`));
}

const row = (page, name) => page.locator(`.dependencyRow:has(.item[data-name="${name}"])`);
const settle = (page) => page.waitForTimeout(450);
const dialogs = (page) => page.locator("#dialogWindow").count();
const dialog = (page) => page.frameLocator("#dialogWindow");
const footer = (page) => page.locator("#lastText").innerText();
const update = async (page, name) => {
  await row(page, name).locator(".new").click();
  await settle(page);
};
const remove = async (page, name) => {
  await row(page, name).hover();
  await row(page, name).locator(".rowRemove").click();
  await settle(page);
};

const flows = {
  async quick(page) {
    await page.click('.item[data-name="heapless"]');
    const before = await row(page, "tokio").innerText();
    await update(page, "tokio");
    assert.equal(await dialogs(page), 0, "a quick update opens no review");
    assert.equal(await footer(page), "tokio updated to 1.46.0");
    assert.equal(await page.locator("#name").innerText(), "heapless", "the selection stays");
    assert.notEqual(await row(page, "tokio").innerText(), before);
    await page.click("#undo");
    await settle(page);
    assert.ok(await page.locator("#lastChange").isHidden());
    assert.equal(await row(page, "tokio").innerText(), before);
    await update(page, "serde");
    assert.match(await footer(page), /^serde updated to 1\.0\./);
  },
  async breaking(page) {
    const arrow = row(page, "embassy-rp").locator(".new");
    assert.match(await arrow.getAttribute("class"), /breaking/);
    await update(page, "embassy-rp");
    assert.equal(await dialogs(page), 1);
    assert.match(await dialog(page).locator("#title").innerText(), /embassy-rp/);
  },
  async inherited(page) {
    await page.selectOption("#scope", "firmware");
    await settle(page);
    await update(page, "embassy-rp");
    assert.equal(await dialogs(page), 1, "the workspace change opens its review");
    assert.match(await dialog(page).locator("#summary").innerText(), /firmware/);
    await dialog(page).locator("#apply").click();
    await settle(page);
    assert.equal(await footer(page), "Changes applied");
    assert.equal(await page.locator("#scope").inputValue(), "firmware");
  },
  async remove(page) {
    await remove(page, "tokio");
    assert.equal(await dialogs(page), 1, "one click opens the confirmation");
    assert.match(await dialog(page).locator("#title").innerText(), /Remove tokio/);
  },
  async removed(page) {
    await remove(page, "tokio");
    await dialog(page).locator("#cancel").click();
    await settle(page);
    assert.equal(await row(page, "tokio").count(), 1);
    await remove(page, "tokio");
    await dialog(page).locator("#apply").click();
    await settle(page);
    assert.equal(await row(page, "tokio").count(), 0);
    assert.equal(await footer(page), "Changes applied");
    await page.click("#undo");
    await settle(page);
    assert.equal(await row(page, "tokio").count(), 1);
  },
  async failed(page) {
    await page.evaluate(() => (window.FAIL = 1));
    await update(page, "serde");
    assert.match(await page.locator("#status").innerText(), /Cargo could not resolve/);
    await remove(page, "tokio");
    assert.equal(await dialogs(page), 1, "the next change opens its review");
  },
  async "update-all"(page) {
    await page.click("#updateAll");
    await settle(page);
    assert.equal(await dialogs(page), 1);
  },
  async scroll(page) {
    const rows = () =>
      page.evaluate(() =>
        Number(document.querySelector(".availableWindow")?.style.getPropertyValue("--rows") || 0),
      );
    const before = await rows();
    for (let i = 0; i < 4; i++) {
      await page.evaluate(() => {
        const list = document.querySelector("#list");
        list.scrollTop = list.scrollHeight;
      });
      await page.waitForTimeout(350);
    }
    assert.ok((await rows()) > before, "scrolling loads more crates");
  },
};

const browser = await chromium.launch({ executablePath: CHROME });
let failed = 0;
try {
  for (const [name, flow] of Object.entries(flows)) {
    const page = await browser.newPage({ viewport: { width: 1180, height: 340 } });
    page.setDefaultTimeout(30000);
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    try {
      await page.goto(pathToFileURL(join(site, "index.html")).href);
      await page.waitForSelector(".new");
      await settle(page);
      await flow(page);
      assert.deepEqual(errors, []);
      console.log("ok", name);
    } catch (error) {
      failed++;
      console.log("FAIL", name, error.message, errors.join(" | "));
    }
    await page.close();
  }
} finally {
  await browser.close();
  rmSync(site, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
