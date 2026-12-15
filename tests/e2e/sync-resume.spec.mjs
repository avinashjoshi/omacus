import { spawn } from "node:child_process";
import { once } from "node:events";
import { expect, test } from "@playwright/test";
import { includeExistingPages } from "./sync-setup.mjs";

async function open(page, seed) {
  await page.addInitScript((seed) => {
    Object.defineProperty(navigator, "onLine", { get: () => !sessionStorage.offline });
    if (!seed || sessionStorage.seeded) return;
    sessionStorage.seeded = "1";
    const order = ["trip", "harbor"];
    localStorage.setItem("omacus-sync-test:index", JSON.stringify({ order, active: "trip", seeded: true }));
    localStorage.setItem("omacus-sync-test:page:trip", "Trip budget\nferry 3");
    localStorage.setItem("omacus-sync-test:page:harbor", "Harbor\nbread 4");
  }, seed);
  await page.route("**/*", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.hostname !== "127.0.0.1") return route.abort();
    if (url.pathname.startsWith("/v1/")) {
      const headers = request.headers();
      delete headers["if-none-match"];
      const response = await route.fetch({ url: `http://127.0.0.1:8799${url.pathname}`, headers });
      return route.fulfill({ response });
    }
    if (request.resourceType() !== "document") return route.continue();
    const response = await route.fetch();
    const body = (await response.text()).replace('<html lang="en">', '<html lang="en" data-sync-test="1" data-sync-blank="1">');
    await route.fulfill({ response, body });
  });
  await page.goto("/app/?sync=setup");
  await expect(page.locator(".sync-chip")).toHaveAttribute("data-ready", "1");
}

async function network(page, online) {
  await page.evaluate((online) => {
    sessionStorage.offline = online ? "" : "1";
    window.dispatchEvent(new Event(online ? "online" : "offline"));
  }, online);
}

async function checkpoint(page) {
  return page.evaluate(async () => {
    const store = await import("/app/store.js");
    await store.drained();
    const vault = JSON.parse(store.get("sync-vaults")).vaults.at(-1);
    return {
      revision: vault.revision,
      tombs: JSON.parse(vault.tombstones || "[]").map((row) => row.id),
      pending: JSON.parse(vault.pendingPages || "[]"),
      slots: JSON.parse(vault.slots).map((slot) => slot.pageId),
      pages: JSON.parse(vault.base).map(([id]) => id),
    };
  });
}

test("typing while a snapshot is being saved keeps the same text in the page and document", async ({ page }) => {
  await page.route("**/app/sync.js", (route) => route.fulfill({
    contentType: "text/javascript",
    body: "export function mountSync(api) { globalThis.testSync = api; }",
  }));
  await page.goto("/app/");
  await page.waitForFunction(() => !!globalThis.testSync);
  const texts = await page.evaluate(async () => {
    const { EditorView } = await import("/app/editor.js");
    const { docSnapshot, docApply } = await import("/app/pkg/omacus_web.js");
    const editor = EditorView.findFromDOM(document.querySelector(".cm-content"));
    const first = "Harbor\nbread 2\nse";
    editor.dispatch({ changes: { from: 0, to: editor.state.doc.length, insert: first } });
    const reading = testSync.snapshot();
    editor.dispatch({ changes: { from: editor.state.doc.length, insert: "v" } });
    const { doc, pages } = await reading;
    const [id, text] = pages.find(([, text]) => text.startsWith("Harbor\n"));
    const captured = docSnapshot(doc, id);
    const remote = captured.replace("bread", "cake 5\nbread");
    await testSync.apply(docApply(doc, id, remote), [[id, remote]], pages, [], []);
    return { text, captured, shown: editor.state.doc.toString() };
  });
  expect(texts.captured).toBe(texts.text);
  expect(texts.shown).toBe("Harbor\ncake 5\nbread 2\nsev");
});

test("an offline delete and restore survive reload and a failed pull on resume", async ({ browser }) => {
  const box = spawn(process.execPath, ["tests/e2e/sync-box.mjs"], { stdio: ["ignore", "pipe", "inherit"] });
  const a = await browser.newContext({ serviceWorkers: "block" });
  const b = await browser.newContext({ serviceWorkers: "block" });
  try {
    await once(box.stdout, "data");
    const first = await a.newPage();
    const second = await b.newPage();
    await open(first, true);
    await first.getByRole("button", { name: "This is my first device" }).click();
    await first.locator("[data-access-code]").fill("FERRY-40");
    await first.getByRole("button", { name: "Continue" }).click();
    await expect(first.locator(".sync-word")).toHaveCount(12);
    const words = await first.locator(".sync-word").evaluateAll((nodes) => nodes.map((node) => node.dataset.word));
    await first.getByRole("checkbox", { name: "I wrote these down" }).check();
    await first.getByRole("button", { name: "I saved them" }).click();
    for (const ask of await first.locator(".sync-ask").all()) {
      const n = Number((await ask.locator("legend").innerText()).replace(/\D/g, ""));
      await ask.getByRole("button", { name: words[n - 1], exact: true }).click();
    }
    await first.getByRole("button", { name: "These match" }).click();
    await includeExistingPages(first);
    await expect(first.locator("[data-sync-linked]")).toBeVisible();
    await first.locator("[data-action='close-settings']").last().click();
    await open(second, false);
    await second.getByRole("button", { name: "My pages already sync on another device" }).click();
    await second.getByRole("button", { name: "Use recovery words" }).click();
    await second.locator(".sync-phrase").fill(words.join(" "));
    await second.getByRole("button", { name: "Open my pages" }).click();
    await expect(second.locator("[data-sync-linked]")).toBeVisible();
    await second.locator("[data-action='close-settings']").last().click();
    await expect(second.locator('[data-id="trip"]')).toBeVisible();
    await expect(first.locator(".sync-chip")).toHaveAttribute("data-state", "list");

    await network(first, false);
    await first.locator('[data-id="trip"]').click({ button: "right" });
    await first.getByText("Delete page", { exact: true }).click();
    await first.locator("[data-confirm-yes]").click();
    await expect.poll(() => checkpoint(first)).toMatchObject({ tombs: ["trip"], pending: ["trip"] });
    await first.reload();
    await expect(first.locator(".sync-chip")).toHaveAttribute("data-state", "offline");
    const before = await checkpoint(first);
    expect(before.tombs).toEqual(["trip"]);
    const saved = second.waitForResponse((res) => res.request().method() === "PUT" && res.ok());
    await second.evaluate(() => window.omacusReplacePage("harbor", "Harbor\nbread 9"));
    await saved;

    await first.evaluate(() => localStorage.setItem("omacus-sync-test-reset", "pending-test"));
    const failed = first.waitForRequest("**/v1/health");
    await network(first, true);
    await failed;
    expect((await checkpoint(first)).revision).toBe(before.revision);
    await first.evaluate(() => localStorage.removeItem("omacus-sync-test-reset"));
    const reconnected = first.waitForEvent("websocket");
    await first.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
    await reconnected;
    await expect.poll(() => checkpoint(first)).toMatchObject({ tombs: ["trip"], pending: [], pages: ["harbor"] });
    expect((await checkpoint(first)).slots).not.toContain("trip");
    await expect.poll(() => first.evaluate(() => window.omacusPageText("harbor"))).toContain("bread 9");
    await expect(second.locator('[data-id="trip"]')).toHaveCount(0);

    const visible = first.waitForEvent("websocket");
    await first.evaluate(() => {
      Object.defineProperty(document, "hidden", { configurable: true, value: false });
      document.dispatchEvent(new Event("visibilitychange"));
      delete document.hidden;
    });
    await visible;
    await network(first, false);
    await first.locator(".deleted-head").click();
    await first.locator(".deleted-rows button", { hasText: "Trip budget" }).click();
    await first.locator("[data-action='restore-trash']").click();
    await expect.poll(() => checkpoint(first)).toMatchObject({ tombs: [], pending: ["trip"] });
    await first.evaluate(() => window.omacusReplacePage("trip", "Trip budget\nferry 7"));
    await first.evaluate(async () => (await import("/app/store.js")).drained());
    await first.reload();
    await expect(first.locator(".sync-chip")).toHaveAttribute("data-state", "offline");
    expect((await checkpoint(first)).tombs).toEqual([]);
    const updated = second.waitForResponse((res) => res.request().method() === "PUT" && res.ok());
    await second.evaluate(() => window.omacusReplacePage("harbor", "Harbor\nbread 11"));
    await updated;
    await network(first, true);
    await expect.poll(() => first.evaluate(() => window.omacusPageText("harbor"))).toContain("bread 11");
    await expect(second.locator('[data-id="trip"]')).toBeVisible();
    await expect.poll(() => second.evaluate(() => window.omacusPageText("trip"))).toBe("Trip budget\nferry 7");
    await expect.poll(() => checkpoint(second)).toMatchObject({ tombs: [], slots: expect.arrayContaining(["trip"]) });

    const mailbox = "**/v1/mailboxes/*";
    let writes = 0;
    const hideDuringPull = async (route) => {
      if (route.request().method() === "GET") {
        await first.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
      } else if (route.request().method() === "PUT") writes++;
      await route.fallback();
    };
    await first.route(mailbox, hideDuringPull);
    const read = first.waitForResponse(mailbox);
    await first.evaluate(() => window.omacusReplacePage("trip", "Trip budget\nferry 8"));
    await read;
    await first.evaluate(() => navigator.locks.request("omacus-sync-test", () => {}));
    await first.unroute(mailbox, hideDuringPull);
    expect(writes).toBe(0);
    await first.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
    await expect.poll(() => second.evaluate(() => window.omacusPageText("trip"))).toBe("Trip budget\nferry 8");
  } finally {
    await Promise.all([a.close(), b.close()]);
    box.kill();
  }
});
