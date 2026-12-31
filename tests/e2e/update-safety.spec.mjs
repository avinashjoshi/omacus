import { test as base, expect } from "@playwright/test";
import { existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateRawSync } from "node:zlib";

const site = fileURLToPath(new URL("../../site/", import.meta.url));
const app = join(site, "app");
const version = JSON.parse(readFileSync(join(app, "version.json"))).version;
const next = `${version}-next`;
const mural = `#v1.${deflateRawSync("# Mural quote\npaint = 120").toString("base64url")}`;
const types = {
  ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript",
  ".css": "text/css", ".wasm": "application/wasm", ".woff2": "font/woff2",
  ".json": "application/json", ".webmanifest": "application/manifest+json", ".svg": "image/svg+xml", ".png": "image/png",
};
const csp = readFileSync(join(app, "_headers"), "utf8").match(/Content-Security-Policy: (.+)/)[1]
  .replace(/connect-src [^;]+/, "connect-src 'self'");

const test = base.extend({
  host: async ({}, use) => {
    const host = { version, offline: false, missing: false, stale: false, hold: false, held: 0, misses: 0 };
    const server = createServer((req, res) => {
      if (host.offline) return req.socket.destroy();
      const { pathname } = new URL(req.url, "http://127.0.0.1");
      const path = pathname === "/" ? "/index.html" : pathname;
      if (host.hold && path === "/index.html") {
        host.held++;
        return;
      }
      const published = path.match(/^\/v\/([^/]+)\/(.+)$/);
      const build = host.stale && path === "/index.html" ? version : published?.[1] || host.version;
      let name = published?.[2] || path.slice(1);
      if (host.missing && build === next && name === "editor.js") {
        host.misses++;
        name = "index.html";
      }
      const file = join(/^(css|fonts|img)\//.test(name) ? site : app, name);
      if (!existsSync(file) || !types[extname(name)]) return res.writeHead(404).end();
      let body = readFileSync(file);
      if (["index.html", "sw.js", "version.js", "version.json"].includes(name)) {
        body = body.toString().replaceAll(version, build);
        if (name === "index.html") body = body.replaceAll(/src="(\w+\.js)"/g, `src="v/${build}/$1"`);
        if (name === "sw.js") body = body.replace(/const APP_FILES = \[[\s\S]*?\];/, (list) =>
          list.replaceAll(/"([^"]+\.(?:m?js|wasm|webmanifest))"/g, `"v/${build}/$1"`));
        if (name === "sw.js" && host.highlights) body = body.replace("const RELEASE_HIGHLIGHTS = [];",
          `const RELEASE_HIGHLIGHTS = ${JSON.stringify(host.highlights)};`);
      }
      res.writeHead(200, {
        "content-type": types[extname(name)], "cache-control": "no-store",
        "content-security-policy": csp, "x-content-type-options": "nosniff",
      });
      res.end(body);
    });
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    host.url = `http://127.0.0.1:${server.address().port}/?sw=1`;
    try {
      await use(host);
    } finally {
      server.close();
      server.closeAllConnections();
    }
  },
});

async function installed(page, url) {
  await page.goto(url);
  await page.waitForFunction(() => navigator.serviceWorker.controller);
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
}

async function offer(page, host) {
  host.version = next;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(page.locator("[data-open-update]")).toBeVisible();
  await expect.poll(() => page.evaluate(async () => !!(await navigator.serviceWorker.getRegistration()).waiting)).toBe(true);
}

test("a failed manual check can retry without claiming an update is ready", async ({ page, host }) => {
  await installed(page, host.url);
  await page.keyboard.press("Control+,");
  await page.locator("[data-settings-tab=updates]").click();
  const check = page.locator("[data-check-update]");
  const status = page.locator("[data-update-status]");
  await check.click();
  await expect(status).toHaveText("No update is waiting.");
  host.offline = true;
  await check.click();
  await expect(status).toContainText("Couldn’t check");
  await expect(check).toHaveText("Try again");
  await expect(page.locator("[data-open-update]")).toBeHidden();
  await expect(page.locator("[data-settings-reload]")).toBeHidden();
  host.offline = false;
  host.version = next;
  await check.click();
  await expect(page.locator("[data-settings-reload]")).toBeVisible();
  await expect(page.locator("[data-update-title]")).toContainText(next);
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
});

test("the installed app offers notes without moving the notebook or taking the caret", async ({ page, host }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => Object.defineProperty(navigator, "standalone", { value: true }));
  await installed(page, host.url);
  const shortcut = page.locator("[data-open-update]");
  await expect(shortcut).toBeHidden();
  const editor = page.locator(".cm-content");
  await editor.focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.insertText("# Workshop estimate for the afternoon\n18 * 24");
  await page.keyboard.press("ArrowLeft");
  await expect(page.locator(".res").last()).toHaveText("432");
  const geometry = () => page.evaluate(() => {
    const rect = selector => document.querySelector(selector).getBoundingClientRect().toJSON();
    return [rect("[data-title]"), rect(".cm-line:last-child"), rect(".res"),
      document.querySelector(".cm-scroller").scrollTop, getSelection().focusOffset];
  });
  const before = await geometry();
  host.highlights = ["Keep the <total> in view", "Copy a line"];
  await offer(page, host);
  await expect(editor).toBeFocused();
  expect(await geometry()).toEqual(before);
  await page.keyboard.insertText("3");
  await expect(editor).toContainText("18 * 234");
  await shortcut.focus();
  await page.keyboard.press("Enter");
  const detail = page.locator("#panel-updates");
  await expect(detail).toBeVisible();
  await expect(detail).toContainText("Installed web app");
  await expect(detail).toContainText(`Omacus ${next} is ready`);
  await expect(detail.locator("li")).toHaveText(host.highlights);
  await expect(detail.getByRole("link")).toHaveAttribute("href", `https://omacus.com/updates/#v${next}`);
  await expect(detail).not.toContainText("Install as an app");
  await page.getByRole("button", { name: "Later" }).click();
  await expect(detail).toBeHidden();
  await expect(shortcut).toBeFocused();
  await expect(shortcut).toHaveClass(/quiet/);
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
  expect(await page.evaluate(async () => (await navigator.serviceWorker.getRegistration()).waiting.state)).toBe("installed");
});

test.describe("compact toolbar", () => {
  test.use({ viewport: { width: 320, height: 568 }, hasTouch: true, isMobile: true });

  test("a pending device leaves More and Updates reachable on a variable", async ({ page, host }) => {
    await installed(page, `${host.url}&syncCard=approve`);
    await page.locator(".icon-btn[data-action=close-settings]").tap();
    const editor = page.locator(".cm-content");
    await editor.focus();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText("# Market\npeople = 18\n24 * people");
    await expect(page.locator(".res").last()).toHaveText("432");
    await expect(page.locator(".sync-chip-word")).toHaveText("Device waiting");
    await expect(page.locator(".sync-chip-word")).toBeVisible();
    const more = page.locator("[data-menu-button]");
    const update = page.locator("[data-open-update]");
    const title = page.locator("[data-title]");
    await expect(update).toBeHidden();
    await expect(more).toBeInViewport({ ratio: 1 });
    const before = await more.boundingBox();
    expect(before.width).toBeGreaterThanOrEqual(44);
    expect(before.height).toBeGreaterThanOrEqual(44);
    await expect(title).toHaveText("Market");
    const name = await title.boundingBox();
    expect(name.width).toBeGreaterThanOrEqual(44);

    await offer(page, host);
    await expect(editor).toBeFocused();
    expect(await more.boundingBox()).toEqual(before);
    expect(await title.boundingBox()).toEqual(name);
    await expect(update).toBeInViewport({ ratio: 1 });
    await update.tap();
    await expect(page.locator("#panel-updates")).toContainText(next);
    await page.locator("[data-update-later]").tap();
    await more.tap();
    await page.getByRole("menuitem", { name: "Rename variable" }).tap();
    const field = page.locator(".rename-pop input");
    await expect(field).toHaveValue("people");
    await field.fill("guests");
    await field.press("Enter");
    await expect(editor).toBeFocused();
    const text = await editor.evaluate(async node => {
      const { EditorView } = await import(`./v/${document.documentElement.dataset.runningVersion}/editor.js`);
      return EditorView.findFromDOM(node).state.doc.toString();
    });
    expect(text).toBe("# Market\nguests = 18\n24 * guests");
  });
});

async function refuseWrites(page) {
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    const set = Storage.prototype.setItem;
    IDBObjectStore.prototype.put = Storage.prototype.setItem = () => { throw new Error("Full"); };
    window.allowWrites = () => {
      IDBObjectStore.prototype.put = put;
      Storage.prototype.setItem = set;
    };
  });
}

test("Reload retries a failed ordinary save after the debounce and both write queues are empty", async ({ page, host }) => {
  await installed(page, host.url);
  await offer(page, host);
  await refuseWrites(page);
  const editor = page.locator(".cm-content");
  await editor.focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.insertText("# Packing\ncases = 38");
  await expect(page.locator("[data-toast]")).toContainText("Couldn't save");
  await page.evaluate(async () => (await import(new URL("store.js", document.querySelector('script[type=module]').src))).drained());
  await page.locator("[data-open-update]").click();
  await expect(page.locator("[data-update-highlights]")).toBeHidden();
  await page.getByRole("button", { name: "Reload" }).click();
  await expect(page.locator("[data-toast]")).toContainText("Not saved");
  await expect(page.locator("#panel-updates")).toBeHidden();
  await expect(editor).toContainText("cases = 38");
  expect(await page.evaluate(async () => (await navigator.serviceWorker.getRegistration()).waiting.state)).toBe("installed");
  await page.evaluate(() => window.allowWrites());
  await page.locator("[data-open-update]").click();
  await page.getByRole("button", { name: "Retry save and reload" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-running-version", next);
  await expect(editor).toContainText("cases = 38");
  await page.reload();
  await expect(editor).toContainText("cases = 38");
});

test("an edit during activation vetoes Reload, even when that edit has finished saving", async ({ page, host }) => {
  await installed(page, host.url);
  await offer(page, host);
  await page.evaluate(() => {
    const post = ServiceWorker.prototype.postMessage;
    ServiceWorker.prototype.postMessage = function (data, ...args) {
      if (data.type !== "skip-waiting") return post.call(this, data, ...args);
      window.activate = () => post.call(this, data, ...args);
    };
  });
  await page.locator("[data-open-update]").click();
  await page.getByRole("button", { name: "Reload" }).click();
  await page.waitForFunction(() => !!window.activate);
  const editor = page.locator(".cm-content");
  await editor.focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.insertText("# Packing\nboxes = 41");
  await expect.poll(async () => JSON.stringify(await page.context().storageState({ indexedDB: true }))).toContain("boxes = 41");
  await page.evaluate(() => window.activate());
  await expect(page.locator("[data-toast]")).toContainText("Your page changed");
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
  await expect(editor).toBeFocused();
  await page.locator("[data-open-update]").click();
  await page.getByRole("button", { name: "Save and reload" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-running-version", next);
  await expect(editor).toContainText("boxes = 41");
});

test("Reload retries the restored index, not a failed folder creation that was cancelled", async ({ page, host }) => {
  await installed(page, host.url);
  await offer(page, host);
  await page.locator("[data-side-create-toggle]").click();
  await page.locator("[data-side-create] [data-action=new-folder]").click();
  const sheet = page.locator("[data-item-sheet]");
  await sheet.locator("input").fill("Cancelled folder");
  await refuseWrites(page);
  await sheet.locator("[data-item-actions] .primary").click();
  await expect(sheet).toContainText("Couldn't save");
  await page.keyboard.press("Escape");
  await page.evaluate(() => window.allowWrites());
  await page.locator("[data-open-update]").click();
  await page.getByRole("button", { name: "Reload" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-running-version", next);
  await expect(page.locator(".cm-content")).toContainText("Welcome");
  await expect(page.locator(".side-name", { hasText: "Cancelled folder" })).toHaveCount(0);
});

test("Reload asks before saving a shared edit, and Cancel keeps it private", async ({ page, host }) => {
  await installed(page, host.url + mural);
  const editor = page.locator(".cm-content");
  await expect(editor).toContainText("Mural quote");
  await editor.click();
  await page.keyboard.press("ControlOrMeta+End");
  await page.keyboard.insertText("\nvarnish = 27");
  await expect(editor).toContainText("varnish = 27");
  await offer(page, host);
  const reload = page.getByRole("button", { name: "Reload" });
  await page.locator("[data-open-update]").click();
  await reload.click();
  const question = page.locator("[data-confirm]");
  await expect(question).toContainText("shared page");
  await question.getByRole("button", { name: "Cancel" }).click();
  await expect(editor).toContainText("varnish = 27");
  await expect(page).toHaveURL(host.url);
  const data = await page.context().storageState({ indexedDB: true });
  expect(JSON.stringify(data)).not.toContain("varnish = 27");
  expect(JSON.stringify(data)).not.toContain(mural.slice(1));
  await page.locator("[data-open-update]").click();
  await reload.click();
  host.offline = true;
  await question.getByRole("button", { name: "Save and reload" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-running-version", next);
  await expect(page.locator("[data-shared]")).toBeHidden();
  await expect(editor).toContainText("varnish = 27");
  await page.reload();
  await expect(editor).toContainText("varnish = 27");
});

test("a controlled open uses the installed shell without waiting for the origin", async ({ page, host }) => {
  await installed(page, host.url);
  host.hold = true;
  await page.reload({ waitUntil: "domcontentloaded" });
  await expect(page.locator(".cm-content")).toContainText("Welcome");
  expect(host.held).toBe(0);
});

test("a refused copy stays open until Reload can save it", async ({ page, host }) => {
  await installed(page, host.url + mural);
  const editor = page.locator(".cm-content");
  await editor.click();
  await page.keyboard.press("ControlOrMeta+End");
  await page.keyboard.insertText("\nvarnish = 27");
  await offer(page, host);
  const reload = page.getByRole("button", { name: "Reload" });
  await page.locator("[data-open-update]").click();
  await reload.click();
  await refuseWrites(page);
  await page.locator("[data-confirm-yes]").click();
  await expect(page.locator("[data-toast]")).toContainText("Not saved");
  await page.locator("[data-open-update]").click();
  await expect(reload).toBeEnabled();
  await expect(editor).toContainText("varnish = 27");
  await page.evaluate(() => window.allowWrites());
  await reload.click();
  await expect(page.locator("html")).toHaveAttribute("data-running-version", next);
  await expect(editor).toContainText("varnish = 27");
});

test("the new worker rejects HTML pointing at the previous app", async ({ page, host }) => {
  await installed(page, host.url);
  host.version = next;
  host.stale = true;
  await page.evaluate(async () => (await navigator.serviceWorker.getRegistration()).update());
  await expect.poll(() => page.evaluate(async () => !!(await navigator.serviceWorker.getRegistration()).installing)).toBe(false);
  expect(await page.evaluate(async () => !!(await navigator.serviceWorker.getRegistration()).waiting)).toBe(false);
});

test("a missing editor cannot displace the installed shell, even offline", async ({ page, host }) => {
  await installed(page, host.url);
  host.version = next;
  host.missing = true;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect.poll(() => host.misses).toBeGreaterThan(0);
  await expect.poll(() => page.evaluate(async () => !!(await navigator.serviceWorker.getRegistration()).installing)).toBe(false);
  await expect(page.locator("[data-open-update]")).toBeHidden();
  await page.reload({ waitUntil: "domcontentloaded" });
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
  await expect(page.locator(".cm-content")).toContainText("Welcome");
  host.offline = true;
  await page.reload({ waitUntil: "domcontentloaded" });
  await expect(page.locator('meta[name="omacus-version"]')).toHaveAttribute("content", version);
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
  await expect(page.locator(".cm-content")).toContainText("Welcome");
  await expect(page.locator("[data-open-update]")).toBeHidden();
  host.offline = false;
  host.missing = false;
  await offer(page, host);
  await page.locator("[data-open-update]").click();
  await page.getByRole("button", { name: "Reload" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-running-version", next);
  host.offline = true;
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-running-version", next);
  await expect(page.locator(".cm-content")).toContainText("Welcome");
  expect(await page.evaluate(async () => {
    const manifest = await fetch(document.querySelector('link[rel="manifest"]').href);
    const font = await fetch("/fonts/inter-tight-latin.woff2");
    return [manifest.status, font.status];
  })).toEqual([200, 200]);
});
