import { expect, test } from "@playwright/test";

const target = "# Budget\ncatering = 32 * 11\nleft = @workshop.sales - catering";
const pages = {
  home: "# Workshop\nsales = 500",
  spring: "# Budget\ncatering = 20 * 9",
  summer: target,
  winter: "# Budget\n@missing.cost * 4",
  sealed: "OMACUS-LOCK/1\nconcealed body",
};

async function open(page) {
  await page.route("**/app/sync.js", route => route.fulfill({
    contentType: "text/javascript",
    body: "export function mountSync(api) { window.library = api; }",
  }));
  await page.addInitScript(pages => {
    if (!sessionStorage.seeded) {
      sessionStorage.seeded = "yes";
      const folder = (id, name) => ({ type: "folder", id: "folder-" + id, name, children: [{ type: "page", id }] });
      const tree = [{ type: "page", id: "home" }, folder("spring", "Spring"), folder("summer", "Summer")];
      const index = { active: "home", order: Object.keys(pages), tree, seeded: true,
        handles: { home: "workshop", spring: "first", summer: "second", winter: "third", sealed: "concealed" } };
      localStorage.setItem("omacus:index", JSON.stringify(index));
      for (const [id, body] of Object.entries(pages)) localStorage.setItem("omacus:page:" + id, body);
      localStorage.setItem("omacus:trash", JSON.stringify([{ id: "parking", text: "# Permits\ncars = 4", handle: "parking" }]));
    }
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async text => { window.copied = text; } } });
    window.print = () => { window.printed = [document.title, document.querySelector("[data-rendered]").innerText]; };
  }, pages);
  await page.goto("/app/");
  await page.waitForFunction(() => !!window.library);
  await expect(page.locator(".cm-content")).toContainText("Workshop");
}

async function rowPreview(page, id) {
  await page.locator(`[data-id="${id}"] .row-more`).click();
  await page.locator("[data-row-menu]").getByText("Preview & share…").click();
}

async function endOfNote(page) {
  await page.evaluate(async () => {
    const { EditorView } = await import("./editor.js");
    const view = EditorView.findFromDOM(document.querySelector(".cm-content"));
    view.focus();
    view.dispatch({ selection: { anchor: view.state.doc.length } });
  });
}

test("the switcher explains duplicate titles and previews without changing the editor", async ({ page }) => {
  await open(page);
  const editor = page.locator(".cm-content");
  await endOfNote(page);
  await page.keyboard.press("Control+j");
  const field = page.locator("[data-switcher-query]");
  await field.fill("concealed");
  await expect(page.locator("[data-switcher-hits]")).toHaveText(/No matching pages/);
  await field.fill("@second");
  await expect(page.locator("[role=option]")).toHaveText(/Budget.*Summer.*@second/);
  await field.fill("catering");
  await expect(page.locator("[role=option]")).toHaveText([/Spring.*20 \* 9/, /Summer.*32 \* 11/]);
  await field.press("ArrowDown");
  await field.press("Shift+Enter");
  await expect(page.locator("[data-output-context]")).toContainText("Summer");
  await page.keyboard.press("Escape");
  await expect(field).toBeFocused();
  await expect(field).toHaveValue("catering");
  await expect(page.locator("[role=option][aria-selected]")).toContainText("Summer");
  await field.press("Escape");
  await expect(editor).toBeFocused();
  await page.keyboard.insertText("7");
  await expect(editor).toContainText("sales = 5007");
});

test("switcher scope filters results without moving pages or changing the sidebar", async ({ page }) => {
  await open(page);
  await page.evaluate(() => window.library.setSyncPlaces({ vaultName: "Notebook", localIds: ["spring"] }));
  await page.keyboard.press("Control+j");
  await page.locator("[data-switcher-query]").fill("catering");
  const scope = page.locator("[data-switcher-scope]");
  await scope.selectOption("local");
  await expect(page.locator("[role=option]")).toHaveText(/On this device.*Spring/);
  await scope.selectOption("vault");
  await expect(page.locator("[role=option]")).toHaveText(/Notebook.*Summer/);
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-vault-label]")).toHaveText("All pages");
});

test("an unavailable variable prevents a partial snapshot even when the page exists", async ({ page }) => {
  await open(page);
  await endOfNote(page);
  await page.keyboard.insertText("\n@second.missing * 3");
  await page.keyboard.press("Control+p");
  await expect(page.locator("[data-output-sources]")).toContainText("Answers may be incomplete");
  await expect(page.locator("[data-action=copy-output]")).toBeDisabled();
});

test("snapshot, link and PDF use the row, not the open note", async ({ page }) => {
  await open(page);
  await rowPreview(page, "summer");
  await expect(page.locator("[data-output-sources]")).toContainText("@workshop · Workshop");
  await page.locator("[data-action=copy-output]").click();
  const text = await page.evaluate(() => window.copied);
  expect(text).toContain("148");
  expect(text).not.toContain("sales = 500");
  await page.locator("[data-action=export-preview]").click();
  expect(await page.evaluate(() => window.printed)).toEqual(["Budget", expect.stringContaining("148")]);
  await page.locator('[name=output][value=link]').check();
  await expect(page.locator("[data-formulas]")).toHaveText(target);
  await page.locator("[data-action=copy-output]").click();
  expect(await page.evaluate(async () => (await import("./pkg/omacus_web.js")).shareDecode(window.copied.split("#")[1]))).toBe(target);
  await expect(page.locator("[data-output-status]")).toContainText("@second");
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-id=summer] .row-more")).toBeFocused();
  await expect(page.locator("[data-title]")).toHaveText("Workshop");
  await rowPreview(page, "winter");
  await expect(page.locator("[data-output-sources]")).toContainText("@missing");
  await expect(page.locator("[data-action=copy-output]")).toBeDisabled();
});

test("a scrolled editor and its selection remain in place across another row’s preview", async ({ page }) => {
  await open(page);
  await endOfNote(page);
  await page.keyboard.insertText("\n// planning".repeat(100));
  await page.keyboard.press("Shift+ArrowLeft");
  const position = () => page.evaluate(async () => {
    const { EditorView } = await import("./editor.js");
    const view = EditorView.findFromDOM(document.querySelector(".cm-content"));
    return [view.scrollDOM.scrollTop, view.state.selection.main.anchor, view.state.selection.main.head];
  });
  await expect.poll(async () => (await position())[0]).toBeGreaterThan(0);
  const before = await position();
  await rowPreview(page, "summer");
  await page.keyboard.press("Escape");
  await expect.poll(position).toEqual(before);
});

test("shared formulas require consent to use a local namesake; edits survive reload and cancellation", async ({ page }) => {
  await open(page);
  await page.evaluate(async text => { location.hash = (await import("./pkg/omacus_web.js")).shareEncode(text); }, target);
  await expect(page.locator("[data-shared]")).toBeVisible();
  const answers = page.locator(".cm-content");
  await expect(answers).toContainText("352");
  await expect(answers).not.toContainText("148");
  await page.locator("[data-sources]").click();
  await expect(page.locator("[data-confirm-text]")).toContainText("@workshop · Workshop");
  await page.locator("[data-confirm-yes]").click();
  await expect(answers).toContainText("148");
  await endOfNote(page);
  await page.keyboard.insertText("\n// still a draft");
  await page.reload();
  await expect(answers).toContainText("still a draft");
  await expect(answers).not.toContainText("148");
  await page.locator("[data-menu-button]").click();
  await page.locator("[data-action=delete]").click();
  await expect(page.locator("[data-confirm-no]")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(answers).toContainText("still a draft");
  await page.locator("[data-action=save-shared]").click();
  await expect(page.locator("[data-confirm-text]")).toContainText("matching handles");
  await page.locator("[data-confirm-yes]").click();
  await expect(page.locator("[data-shared]")).toBeHidden();
  await expect(answers).toContainText("148");
});

for (const viewport of [{ width: 390, height: 844 }, { width: 568, height: 320 }]) {
  test.describe(`touch at ${viewport.width}`, () => {
    test.use({ viewport, hasTouch: true, isMobile: true });
    test("the menus scroll and Restore opens only the deleted page", async ({ page }) => {
      await open(page);
      await page.locator("[data-menu-button]").tap();
      await page.locator("[data-menu-open=copy]").tap();
      await page.locator("[data-action=preview]").tap();
      await page.locator("[data-action=close-preview]").tap();
      await page.locator(".sheets-toggle").tap();
      await page.locator(".deleted-head").tap();
      await page.locator("[data-trash-id=parking]").tap();
      await page.locator("[data-action=restore-trash]").tap();
      await expect(page.locator(".cm-content")).toContainText("cars = 4");
      await expect(page.locator("[data-title]")).toHaveText("Permits");
      await expect(page.locator("[data-trash-id=parking]")).toHaveCount(0);
      await expect(page.locator("[data-menu-button]")).toBeVisible();
    });

    test("a deleted preview isolates the active note, including keyboard commands", async ({ page }) => {
      await open(page);
      await page.locator(".sheets-toggle").tap();
      await page.locator(".deleted-head").tap();
      const row = page.locator("[data-trash-id=parking]");
      await row.tap();
      await expect(page.locator("[data-title]")).toHaveText("Permits");
      await expect(page.locator("[data-menu-button]")).toBeHidden();
      for (const key of ["Control+Shift+l", "Control+Shift+s", "Control+p", "Control+j", "Control+f", "Delete"]) {
        await page.keyboard.press(key);
      }
      await expect(page.locator("[data-preview-body]")).toContainText("cars = 4");
      expect(await page.evaluate(() => [window.copied, window.printed])).toEqual([undefined, undefined]);
      const purge = page.locator("[data-action=purge-trash]");
      await purge.tap();
      await expect(page.locator("[data-confirm-text]")).toContainText("Permits");
      await expect(page.locator("[data-confirm-no]")).toBeFocused();
      await page.keyboard.press("Tab");
      await page.keyboard.press("Control+f");
      await expect(page.locator("[data-confirm-yes]")).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(purge).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(row).toBeFocused();
      await row.tap();
      await purge.tap();
      await page.locator("[data-confirm-yes]").tap();
      await expect(row).toHaveCount(0);
      await expect(page.locator(".cm-content")).toContainText("sales = 500");
    });
  });
}

test("repeated lines never get a guessed conflict location or answer", async ({ page }) => {
  await open(page);
  await page.evaluate(async () => {
    const { docApply, docMergeDisk, docSnapshot } = await import("./pkg/omacus_web.js");
    const { doc, pages } = await window.library.snapshot();
    const base = docApply(doc, "spring", "# Budget\n20 * 8\n// Later\n20 * 9");
    const merged = docMergeDisk(base, "spring", "# Budget\n20 * 8\n// Later\n20 * 8", "# Budget\n20 * 8\n// Later\n20 * 7");
    await window.library.apply(merged, pages.map(([id]) => [id, docSnapshot(merged, id)]), pages, [], []);
  });
  await expect(page.locator("[data-pick-ours]")).toHaveText("20 * 8");
  await expect(page.locator("[data-pick-detail]")).not.toContainText("Line");
  await expect(page.locator("[data-pick-impact]")).toBeEmpty();
  await page.locator("[data-pick-other]").click();
  await expect(page.locator("[data-pick]")).toBeHidden();
  await page.locator("[data-id=spring] .side-name").click();
  await expect(page.locator(".cm-line").last()).toContainText("20 * 7");
});

test("deferred choices survive reopening and Keep both creates a separate page", async ({ page }) => {
  await open(page);
  await page.evaluate(async () => {
    const { docMergeDisk, docSnapshot } = await import("./pkg/omacus_web.js");
    const { doc, pages } = await window.library.snapshot();
    const merged = docMergeDisk(doc, "spring", "# Budget\ncatering = 20 * 8", "# Budget\ncatering = 20 * 7");
    await window.library.apply(merged, pages.map(([id]) => [id, docSnapshot(merged, id)]), pages, [], []);
  });
  await expect(page.locator("[data-pick-detail]")).toContainText("Spring");
  await expect(page.locator("[data-pick-impact]")).toContainText("from 160 to 140");
  await page.keyboard.press("Escape");
  await expect(page.locator("[data-review]")).toBeVisible();
  await page.reload();
  await expect(page.locator("[data-pick-theirs]")).toContainText("20 * 7");
  await page.locator("[data-pick-later]").click();
  await page.locator("[data-review]").click();
  await page.locator("[data-pick-both]").click();
  await expect(page.locator("[data-pick]")).toBeHidden();
  await page.reload();
  await page.waitForFunction(() => !!window.library);
  const saved = await page.evaluate(async () => {
    const { pages, doc } = await window.library.snapshot();
    const { docConflicts } = await import("./pkg/omacus_web.js");
    return { pages: Object.fromEntries(pages), conflicts: JSON.parse(docConflicts(doc)) };
  });
  expect(saved.conflicts).toEqual([]);
  expect(saved.pages.spring).toBe("# Budget\ncatering = 20 * 8");
  expect(Object.values(saved.pages)).toContain("# Budget\ncatering = 20 * 7");
});
