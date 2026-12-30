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
  await expect(page.locator("[data-update-banner]")).toBeVisible();
  await expect.poll(() => page.evaluate(async () => !!(await navigator.serviceWorker.getRegistration()).waiting)).toBe(true);
}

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
  await reload.click();
  const question = page.locator("[data-confirm]");
  await expect(question).toContainText("shared page");
  await question.getByRole("button", { name: "Cancel" }).click();
  await expect(editor).toContainText("varnish = 27");
  await expect(page).toHaveURL(host.url);
  const data = await page.context().storageState({ indexedDB: true });
  expect(JSON.stringify(data)).not.toContain("varnish = 27");
  expect(JSON.stringify(data)).not.toContain(mural.slice(1));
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
  await reload.click();
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    const set = Storage.prototype.setItem;
    IDBObjectStore.prototype.put = Storage.prototype.setItem = () => { throw new Error("Full"); };
    window.allowWrites = () => {
      IDBObjectStore.prototype.put = put;
      Storage.prototype.setItem = set;
    };
  });
  await page.locator("[data-confirm-yes]").click();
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
  await expect(page.locator("[data-update-banner]")).toBeHidden();
  await page.reload({ waitUntil: "domcontentloaded" });
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
  await expect(page.locator(".cm-content")).toContainText("Welcome");
  host.offline = true;
  await page.reload({ waitUntil: "domcontentloaded" });
  await expect(page.locator('meta[name="omacus-version"]')).toHaveAttribute("content", version);
  await expect(page.locator("html")).toHaveAttribute("data-running-version", version);
  await expect(page.locator(".cm-content")).toContainText("Welcome");
  await expect(page.locator("[data-update-banner]")).toBeHidden();
  host.offline = false;
  host.missing = false;
  await offer(page, host);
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
