import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  await page.route("https://**", route => route.abort());
});

async function holdEngine(page, engine, url) {
  const path = `**/pkg/omacus_${engine}_bg.wasm*`;
  let resume;
  const held = new Promise(resolve => { resume = resolve; });
  await page.route(path, async route => {
    await held;
    await route.continue();
  }, { times: 1 });
  await Promise.all([page.waitForRequest(path), url ? page.goto(url) : page.reload()]);
  return resume;
}

async function saved(page) {
  const { origins } = await page.context().storageState({ indexedDB: true });
  const db = origins[0].indexedDB.find(db => db.name === "omacus");
  const entries = db.stores.find(store => store.name === "kv").records;
  const data = new Map(entries.map(({ key, value }) => [key, value]));
  const { order, active, tree, handles } = JSON.parse(data.get("index"));
  return { order, active, tree, handles, texts: order.map(id => data.get("page:" + id)), doc: data.get("library-doc") };
}

async function newPage(page, text) {
  await page.locator("[data-side-create-toggle]").click();
  await page.locator("[data-create-destination]").first().click();
  await page.keyboard.type(text);
}

async function savedLibrary(page) {
  await page.goto("/app/");
  await page.locator('[data-sync-status][data-ready="1"]').waitFor({ state: "attached" });
  await newPage(page, "32+5");
  await expect.poll(async () => (await saved(page)).texts[0]).toBe("32+5");
  await page.evaluate(async () => (await import("/app/store.js")).drained());
  const original = await saved(page);
  expect(original.order.length).toBeGreaterThan(1);
  expect(await page.evaluate(async ({ order, doc }) => {
    const { docSnapshot } = await import("/app/pkg/omacus_web.js");
    const bytes = Uint8Array.from(atob(doc), c => c.charCodeAt(0));
    return order.map(id => docSnapshot(bytes, id));
  }, original)).toEqual(original.texts);
  return original;
}

test("New cannot replace the page list while the calculator is loading", async ({ page }) => {
  const original = await savedLibrary(page);
  const resume = await holdEngine(page, "web");
  const create = page.locator("[data-side-create-toggle]");
  await create.click({ force: true });
  await page.keyboard.press("Enter");
  await page.keyboard.type("77");
  expect(await saved(page)).toEqual(original);
  await expect(create).toBeDisabled();
  await expect(page.locator(".rail [data-action=new]")).toBeDisabled();
  await expect(page.locator(".rail [data-action=new-folder]")).toBeDisabled();
  await expect(page.locator("[data-action=import]")).toBeDisabled();
  await page.keyboard.press("Control+j");
  await expect(page.locator("[data-switcher]")).toBeHidden();
  resume();
  await expect(page.locator("[data-title]")).toHaveText("32+5");
  await newPage(page, "77");
  await expect.poll(async () => (await saved(page)).texts[0]).toBe("77");
  await page.reload();
  await expect(page.locator("[data-title]")).toHaveText("77");
  const reopened = await saved(page);
  expect(reopened.order).toEqual([reopened.active, ...original.order]);
  expect(reopened.tree.slice(1)).toEqual(original.tree);
  expect(reopened.handles).toMatchObject(original.handles);
  expect(reopened.texts).toEqual(["77", ...original.texts]);
  await page.locator(`[data-id="${original.active}"] .side-name`).click();
  await expect(page.locator(".cm-content")).toContainText("32+5");
});

test("consecutive New pages each take their first digits", async ({ page }) => {
  const original = await savedLibrary(page);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await newPage(page, "77");
  await newPage(page, "88");
  expect(errors).toEqual([]);
  await expect.poll(async () => (await saved(page)).texts).toEqual(["88", "77", ...original.texts]);
  await page.reload();
  await expect(page.locator("[data-title]")).toHaveText("88");
  expect((await saved(page)).texts).toEqual(["88", "77", ...original.texts]);
});

test("an engine failure leaves recovery available without a writable blank page", async ({ page }) => {
  const original = await savedLibrary(page);
  await page.route("**/pkg/omacus_web_bg.wasm*", route => route.abort(), { times: 1 });
  await page.reload();
  await expect(page.locator("[data-boot-pages]")).toContainText("32+5");
  await expect(page.locator("[data-boot-export]")).toBeVisible();
  await expect(page.locator("[data-side-create-toggle]")).toBeDisabled();
  await page.keyboard.type("77");
  await page.reload();
  await expect(page.locator("[data-title]")).toHaveText("32+5");
  expect(await saved(page)).toEqual(original);
});

test("a restored desktop page takes input before sync loads", async ({ page }) => {
  const original = await savedLibrary(page);
  const resume = await holdEngine(page, "sync_web");
  await expect(page.locator("[data-title]")).toHaveText("32+5");
  await page.keyboard.type("77");
  expect(await page.locator(".cm-content").evaluate(node => node === document.activeElement)).toBe(true);
  await expect.poll(async () => (await saved(page)).texts[0]).toBe("7732+5");
  await page.keyboard.press("Control+f");
  resume();
  await expect(page.locator("[data-sync-status]")).toHaveAttribute("data-ready", "1");
  await expect(page.locator("[data-page-find-input]")).toBeFocused();
  await page.reload();
  await expect(page.locator("[data-title]")).toHaveText("7732+5");
  const reopened = await saved(page);
  expect(reopened.order).toEqual(original.order);
  expect(reopened.texts).toEqual(["7732+5", ...original.texts.slice(1)]);
});

test("opening an already saved share link respects focus in search", async ({ page }) => {
  const original = await savedLibrary(page);
  const hash = await page.evaluate(async text => (await import("/app/pkg/omacus_web.js")).shareEncode(text), original.texts[1]);
  const resume = await holdEngine(page, "web", `/app/?open#${hash}`);
  const search = page.locator("[data-side-search]");
  await search.fill("Welcome");
  resume();
  await expect(page.locator("[data-sync-status]")).toHaveAttribute("data-ready", "1");
  await expect(page.locator("[data-title]")).toHaveText("Welcome to Omacus");
  await expect(search).toBeFocused();
  expect((await saved(page)).texts).toEqual(original.texts);
});

test("a link to sync setup does not send input to the page under the dialog", async ({ page }) => {
  const original = await savedLibrary(page);
  const resume = await holdEngine(page, "sync_web", "/app/?sync=setup");
  await expect(page.locator("[data-title]")).toHaveText("32+5");
  await page.keyboard.type("77");
  await expect(page.locator(".cm-content")).not.toBeFocused();
  resume();
  await expect(page.locator("[data-settings-panel=sync]")).toBeVisible();
  await expect(page.locator(".settings-card :focus")).toHaveCount(1);
  await page.reload();
  await expect(page.locator("[data-title]")).toHaveText("32+5");
  expect(await saved(page)).toEqual(original);
});

test.describe("touch startup", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 844, height: 390 } });

  test("even at desktop width the page opens to read, but New takes focus", async ({ page }) => {
    const resume = await holdEngine(page, "sync_web", "/app/");
    const editor = page.locator(".cm-content");
    await expect(editor).toContainText("Welcome");
    await expect(editor).not.toBeFocused();
    resume();
    await expect(page.locator("[data-sync-status]")).toHaveAttribute("data-ready", "1");
    await expect(editor).not.toBeFocused();
    await page.locator(".sheets-toggle").tap();
    await expect(page.locator("[data-side-create-toggle]")).toBeInViewport();
    await newPage(page, "77");
    await expect(editor).toBeFocused();
    await expect(page.locator("[data-title]")).toHaveText("77");
  });
});
