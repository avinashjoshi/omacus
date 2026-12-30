import { expect, test } from "@playwright/test";

async function open(page, text, { refresh = false, worker = true, merge = false } = {}) {
  if (merge) await page.route("**/app/sync.js", route => route.fulfill({
    contentType: "text/javascript",
    body: "export function mountSync(api) { window.library = api; }",
  }));
  await page.addInitScript(({ text, refresh, worker }) => {
    const pages = { plan: text, basis: "# Basis\ncost = 10", other: "# Other\nvalue = @source.cost" };
    localStorage.setItem("omacus:index", JSON.stringify({
      active: "plan", order: Object.keys(pages), handles: { plan: "plan", basis: "source", other: "other" }, seeded: true,
    }));
    for (const [id, body] of Object.entries(pages)) localStorage.setItem("omacus:page:" + id, body);
    localStorage.setItem("omacus:rates", JSON.stringify({ rates: { USD: 1, EUR: 0.8 }, at: refresh ? 0 : Date.now() }));
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async text => { window.copied = text; } } });
    window.print = () => { window.printed = document.querySelector("[data-page-preview-body]").textContent; };
    window.jobs = [];
    window.held = [];
    if (!worker) {
      window.Worker = undefined;
      return;
    }
    window.Worker = class extends Worker {
      constructor(...args) {
        super(...args);
        this.addEventListener("message", event => {
          if (event.data.type === "copy" && window.holdCopy) {
            event.stopImmediatePropagation();
            window.finishCopy = () => this.onmessage(event);
          }
          if (event.data.type !== "sheet" || !event.data.done) return;
          window.replay = () => this.onmessage(event);
          if (!window.hold) return;
          event.stopImmediatePropagation();
          window.held.push(window.replay);
        });
      }
      postMessage(job, ...args) {
        window.jobs.push(job.type);
        super.postMessage(job, ...args);
      }
    };
  }, { text, refresh, worker });
  await page.goto("/app/");
  if (merge) await page.waitForFunction(() => !!window.library);
}

async function remote(page, id, body) {
  await page.evaluate(async ({ id, body }) => {
    const { docApply } = await import("./pkg/omacus_web.js");
    const { pages, doc } = await window.library.snapshot();
    const next = pages.map(row => row[0] === id ? [id, body] : row);
    await window.library.apply(docApply(doc, id, body), next, pages, [], []);
  }, { id, body });
}

async function copyPage(page, action = "copy") {
  await page.evaluate(() => { window.copied = null; });
  await page.locator("[data-menu-button]").click();
  await page.locator('[data-menu-open="copy"]').click();
  await page.locator(`[data-menu] [data-action="${action}"]`).click();
  await page.waitForFunction(() => window.copied !== null);
  return page.evaluate(() => window.copied);
}

for (const worker of [true, false]) {
  test(`a merged source updates an unchanged linked page ${worker ? "in the worker" : "without a worker"}`, async ({ page }) => {
    await open(page, "# Plan\n@source.cost * 3", { worker, merge: true });
    const current = page.locator(".cm-line .res:not(.stale)");
    await expect(current).toHaveText("30");
    await page.evaluate(() => { window.jobs.length = 0; });
    await remote(page, "other", "# Other\nvalue = 9");
    expect(await copyPage(page)).toContain("30");
    expect(await page.evaluate(() => window.jobs)).toEqual([]);
    await remote(page, "basis", "# Basis\ncost = 15");
    expect(await copyPage(page)).toContain("45");
    await expect(current).toHaveText("45");
    expect(await page.evaluate(() => window.jobs.filter(job => job === "sheet"))).toHaveLength(worker ? 1 : 0);
  });
}

test("a source edit in a second tab updates the linked answer without reopening", async ({ page, context }) => {
  await open(page, "# Plan\n@source.cost * 2");
  const answer = page.locator(".cm-line .res:not(.stale)");
  await expect(answer).toHaveText("20");
  const other = await context.newPage();
  await other.goto("/app/");
  await other.locator('[data-id="basis"] .side-name').click();
  await other.locator(".cm-content").focus();
  await other.keyboard.press("Control+a");
  await other.keyboard.insertText("# Basis\ncost = 38");
  await expect.poll(() => page.evaluate(async () => (await import("./store.js")).get("page:basis")?.trimEnd()))
    .toBe("# Basis\ncost = 38");
  expect(await copyPage(page)).toContain("76");
  await expect(answer).toHaveText("76");
});

test("choosing the other version of a source line updates the linked answer", async ({ page }) => {
  await open(page, "# Plan\n@source.cost * 3", { merge: true });
  const answer = page.locator(".cm-line .res:not(.stale)");
  await expect(answer).toHaveText("30");
  await page.evaluate(async () => {
    const { docMergeDisk, docSnapshot } = await import("./pkg/omacus_web.js");
    const { pages, doc } = await window.library.snapshot();
    const merged = docMergeDisk(doc, "basis", "# Basis\ncost = 12", "# Basis\ncost = 15");
    const next = pages.map(([id]) => [id, docSnapshot(merged, id)]);
    await window.library.apply(merged, next, pages, [], []);
  });
  await expect(answer).toHaveText("36");
  await page.locator("[data-pick-other]").click();
  await expect(page.locator("[data-pick]")).toBeHidden();
  expect(await copyPage(page)).toContain("45");
  await expect(answer).toHaveText("45");
});

test("only the latest indirect source can update a preview that's already open", async ({ page }) => {
  await open(page, "# Plan\n@other.value * 3", { merge: true });
  await expect(page.locator(".cm-line .res")).toHaveText("30");
  await page.keyboard.press("Control+p");
  const pill = page.locator("[data-page-preview-body] .pill");
  await expect(pill).toContainText("30");
  await page.evaluate(() => { window.hold = true; });
  await remote(page, "basis", "# Basis\ncost = 12");
  await expect(pill).toHaveCount(0);
  await page.waitForFunction(() => window.held.length === 1);
  await remote(page, "basis", "# Basis\ncost = 15");
  await page.waitForFunction(() => window.held.length === 2);
  await page.evaluate(() => { window.held[1](); window.held[0](); });
  await expect(pill).toContainText("45");
  await pill.click();
  expect(await page.evaluate(() => window.copied)).toBe("45");
});

test("a rate refresh invalidates copies before the worker replies and ignores an old reply", async ({ page }) => {
  let release;
  const ready = new Promise(resolve => { release = resolve; });
  await page.route("https://open.er-api.com/**", async route => {
    await ready;
    await route.fulfill({ json: { rates: { USD: 1, EUR: 0.9 } } });
  });
  await open(page, "# Plan\n$10 in EUR", { refresh: true });
  const answer = page.locator(".cm-line .res");
  await expect(answer).toHaveText("8 EUR");
  await page.evaluate(() => { window.old = window.replay; window.hold = true; });
  release();
  await page.waitForFunction(() => window.held.length === 1);
  await page.evaluate(() => window.old());
  expect(await copyPage(page, "markdown")).toContain("9 EUR");
  await expect(answer).toHaveClass(/stale/);
  await page.evaluate(() => { window.held.shift()(); window.old(); });
  await expect(answer).toHaveText("9 EUR");
  await expect(answer).not.toHaveClass(/stale/);
});

test("an open tab follows fresh rates saved in another tab", async ({ page, context }) => {
  await page.clock.setFixedTime(new Date("2026-01-10T12:00:00Z"));
  await open(page, "# Plan\n$10 in EUR");
  const answer = page.locator(".cm-line .res:not(.stale)");
  await expect(answer).toHaveText("8 EUR");
  const other = await context.newPage();
  await other.clock.setFixedTime(new Date("2026-01-11T12:00:00Z"));
  await other.route("https://open.er-api.com/**", route => route.fulfill({ json: { rates: { USD: 1, EUR: 0.9 } } }));
  await other.goto("/app/");
  await expect(other.locator(".cm-line .res")).toHaveText("9 EUR");
  await expect.poll(() => page.evaluate(async () => JSON.parse((await import("./store.js")).get("rates")).rates.EUR))
    .toBe(0.9);
  expect(await copyPage(page)).toContain("9 EUR");
  await expect(answer).toHaveText("9 EUR");
});

test("a copy in progress does not publish a superseded source value", async ({ page }) => {
  await open(page, "# Plan\n@source.cost * 3", { merge: true });
  await expect(page.locator(".cm-line .res")).toHaveText("30");
  await page.evaluate(() => { window.hold = window.holdCopy = true; });
  await page.locator(".cm-content").focus();
  await page.keyboard.press("Control+End");
  await page.keyboard.insertText(" + 1");
  await page.keyboard.press("Control+Shift+s");
  await page.waitForFunction(() => !!window.finishCopy);
  await remote(page, "basis", "# Basis\ncost = 15");
  await page.evaluate(() => { window.holdCopy = false; window.finishCopy(); });
  await page.waitForFunction(() => !!window.copied);
  expect(await page.evaluate(() => window.copied)).toContain("46");
});

test("a forward link cannot copy its old value after an edit below it", async ({ page }) => {
  await open(page, "# Plan\n1 + 1\n@plan.amount * 3\namount = 2");
  const rows = page.locator(".cm-line .res");
  await expect(rows).toHaveText(["2", "6", "2"]);
  await page.evaluate(() => { window.hold = true; });
  await page.locator(".cm-content").focus();
  await page.keyboard.press("Control+End");
  await page.keyboard.press("1");
  await page.waitForFunction(() => window.held.length === 1);
  await rows.nth(1).click();
  expect(await page.evaluate(() => window.copied)).toBeUndefined();
  await rows.first().click();
  expect(await page.evaluate(() => window.copied)).toBe("2");
  await page.evaluate(() => window.held.shift()());
  await expect(rows.nth(1)).toHaveText("63");
});

test("dimmed results cannot be copied or printed while typing", async ({ page }) => {
  await open(page, "# Plan\ncost = 3\ncost * 3");
  const answer = page.locator(".cm-line").last().locator(".res");
  await expect(answer).toHaveText("9");
  await page.evaluate(async () => {
    const { EditorView } = await import("./editor.js");
    const view = EditorView.findFromDOM(document.querySelector(".cm-content"));
    window.hold = true;
    const to = view.state.doc.line(2).to;
    view.dispatch({ changes: { from: to - 1, to, insert: "5" } });
  });
  await expect(answer).toHaveClass(/stale/);
  await answer.click();
  expect.soft(await page.evaluate(() => window.copied)).toBeUndefined();
  await page.keyboard.press("Control+p");
  await expect(page.locator("[data-page-preview]")).toBeVisible();
  expect.soft(await page.locator("[data-page-preview-body] .pill").allTextContents()).toEqual([]);
  await page.locator('[data-action="export-preview"]').evaluate(button => button.click());
  expect.soft(await page.evaluate(() => window.printed)).toBeUndefined();
  await page.waitForFunction(() => window.held.length === 1);
  await page.evaluate(() => window.held.shift()());
  await expect(page.locator("[data-page-preview-body] .pill").last()).toContainText("15");
  await page.locator('[data-action="print-preview"]').click();
  expect(await page.evaluate(() => window.printed)).toContain("15");
  await page.keyboard.press("Escape");
  await answer.click();
  expect(await page.evaluate(() => window.copied)).toBe("15");
});
