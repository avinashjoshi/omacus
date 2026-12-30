import { expect, test } from "@playwright/test";

test.use({ serviceWorkers: "block" });

async function incoming(page, change) {
  await page.evaluate(async (change) => {
    const { docApply, docNoteState } = await import("/app/pkg/omacus_web.js");
    const { doc, pages } = await testSync.snapshot();
    const rows = new Map(pages);
    let next = doc;
    if (change.text) {
      rows.set(change.id, change.text);
      next = docApply(doc, change.id, change.text);
    }
    const trash = change.remove ? [{ id: change.id, text: rows.get(change.id) }] : [];
    if (change.remove) rows.delete(change.id);
    const order = [...rows.keys()];
    if (change.first) order.unshift(...order.splice(order.indexOf(change.id), 1));
    const sidebar = order.map((id, index) => ({ kind: "page", parent: "", id, index }));
    await testSync.apply(docNoteState(next, JSON.stringify({ sidebar, trash })),
      order.map(id => [id, rows.get(id)]), pages, [], change.remove ? [change.id] : []);
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  }, change);
}

for (const touch of [false, true]) {
  test.describe(touch ? "touch drawer" : "wide sidebar", () => {
    test.use({
      viewport: touch ? { width: 390, height: 844 } : { width: 1280, height: 800 },
      hasTouch: touch, isMobile: touch,
    });

    test.beforeEach(async ({ page }) => {
      await page.route("https://**", route => route.abort());
      await page.route("**/app/sync.js", route => route.fulfill({
        contentType: "text/javascript",
        body: `export function mountSync(api) {
          globalThis.testSync = api;
          api.setSyncPlaces({ vaultName: "My pages", localIds: [] });
        }`,
      }));
      await page.addInitScript(() => {
        const order = Array.from({ length: 40 }, (_, i) => `log${i + 1}`);
        localStorage.setItem("omacus:index", JSON.stringify({ order, active: "log16", seeded: true }));
        order.forEach((id, i) => localStorage.setItem("omacus:page:" + id, `# Ledger ${i + 1}\n4+7`));
      });
      await page.goto("/app/");
      await page.waitForFunction(() => !!globalThis.testSync);
      if (touch) await page.locator(".sheets-toggle").tap();
      await page.locator("[data-sheets]").evaluate(list => { list.scrollTop = 360; });
    });

    test("keep the visible pages in place when pages arrive or move above them", async ({ page }) => {
      const list = page.locator("[data-sheets]");
      const current = list.locator("[aria-current]");
      const first = list.locator(".side-row").first();
      const top = () => current.evaluate(row => row.getBoundingClientRect().top);
      await expect(current).toBeInViewport();
      const y = await top();
      const step = await current.evaluate(row => row.offsetHeight);
      const menu = list.locator('[data-id="log18"] .row-more');
      await menu.focus();
      await incoming(page, { id: "fresh", text: "# Fresh", first: true });
      await expect(first).toHaveText("Fresh");
      expect(await top()).toBe(y);
      await incoming(page, { id: "log40", first: true });
      await expect(first).toHaveText("Ledger 40");
      expect(await top()).toBe(y);
      await expect(menu).toBeFocused();
      await menu.press("Enter");
      await incoming(page, { id: "fresh", remove: true });
      await expect(list.locator('[data-id="fresh"]')).toHaveCount(0);
      expect(await top()).toBe(y);
      expect(await list.evaluate(list => list.scrollTop)).toBe(360 + step);
      await expect(current).toHaveAttribute("data-id", "log16");
      await page.locator("[data-row-menu]").getByText("Move up").click();
      await expect(list.locator('[data-id="log16"] + .side-row')).toHaveText("Ledger 18");
      await list.evaluate(list => { list.scrollTop = 0; });
      await incoming(page, { id: "log39", first: true });
      await expect(first).toBeInViewport();
      await expect(first).toHaveText("Ledger 39");
      expect(await list.evaluate(list => list.scrollTop)).toBe(0);
    });

    test("body edits leave row controls alone and a rename updates its label", async ({ page }) => {
      const button = page.locator('[data-id="log18"] .side-name');
      await button.focus();
      const original = await button.elementHandle();
      await incoming(page, { id: "log18", text: "# Ledger 18\n4+8" });
      expect(await original.evaluate(node => node === document.activeElement)).toBe(true);
      await incoming(page, { id: "log18", text: "# Ferry\n4+8" });
      await expect(button).toHaveText("Ferry");
      await expect(button).toBeFocused();
      await button.press("Enter");
      await expect(page.locator(".side-row[aria-current]")).toHaveAttribute("data-id", "log18");
      const doc = await page.evaluate(async () => {
        const { EditorView } = await import("/app/editor.js");
        return EditorView.findFromDOM(document.querySelector(".cm-content")).state.doc.toString();
      });
      expect(doc).toBe("# Ferry\n4+8");
    });

    test("a new page above the list does not interrupt typing", async ({ page }) => {
      const current = page.locator(".side-row[aria-current]");
      const y = await current.evaluate(row => row.getBoundingClientRect().top);
      if (touch) await page.locator(".sheets-toggle").tap();
      await page.evaluate(async () => {
        const { EditorView } = await import("/app/editor.js");
        const editor = EditorView.findFromDOM(document.querySelector(".cm-content"));
        editor.focus();
        editor.dispatch({ selection: { anchor: editor.state.doc.length - 2 } });
      });
      await page.keyboard.type("1");
      await incoming(page, { id: "fresh", text: "# Fresh", first: true });
      await expect(page.locator(".cm-content")).toBeFocused();
      await page.keyboard.type("2");
      const model = await page.evaluate(async () => {
        const { EditorView } = await import("/app/editor.js");
        const { doc, selection } = EditorView.findFromDOM(document.querySelector(".cm-content")).state;
        return [doc.toString(), selection.main.head];
      });
      expect(model).toEqual(["# Ledger 16\n412+7", "# Ledger 16\n412".length]);
      if (touch) {
        await expect(page.locator(".sheets-toggle")).toHaveAttribute("aria-expanded", "false");
        await page.locator(".sheets-toggle").tap();
      }
      await expect(current).toHaveAttribute("data-id", "log16");
      expect(await current.evaluate(row => row.getBoundingClientRect().top)).toBe(y);
    });
  });
}
