import { expect, test } from "@playwright/test";

async function openNotebook(page) {
  await page.goto("/app/");
  await expect(page.locator("[data-sync-status]")).toHaveAttribute("data-ready", "1");
}

test("the rail stays put, shortcuts filter and the page keeps its caret", async ({ page }) => {
  await page.setViewportSize({ width: 980, height: 600 });
  await openNotebook(page);
  const editor = page.locator(".cm-content");
  await editor.focus();
  await page.keyboard.press("Control+a");
  await page.keyboard.insertText("12 + 34");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Control+,");
  const rail = page.getByRole("tablist");
  const first = page.getByRole("tab", { name: "Appearance & editing" });
  await expect(first).toBeFocused();
  await expect(rail.getByRole("tab")).toHaveCount(6);
  const top = (await first.boundingBox()).y;
  await page.keyboard.press("End");
  await expect(page.getByRole("tab", { name: "Help & About" })).toBeFocused();
  await page.getByText("Keyboard shortcuts", { exact: true }).click();
  const search = page.getByRole("searchbox", { name: "Search shortcuts" });
  await search.fill("shift");
  await expect(page.locator(".shortcut-list dd:visible")).toHaveText([
    "Copy with answers", "Copy as a Markdown table", "Share a link",
  ]);
  await search.fill("nothing here");
  await expect(page.getByText("No matching shortcuts.")).toBeVisible();
  await search.clear();
  await page.keyboard.press("Control+j");
  await expect(search).toBeFocused();
  await page.locator("[data-build-hash]").scrollIntoViewIfNeeded();
  expect(await page.locator("#panel-about").evaluate(node => node.scrollTop)).toBeGreaterThan(0);
  expect((await first.boundingBox()).y).toBe(top);
  await page.locator("[data-show-updates]").click();
  await expect(page.getByRole("tabpanel", { name: "Updates" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor).toBeFocused();
  await page.keyboard.insertText("5");
  await expect(editor.locator(".cm-line").first()).toContainText("12 + 354");
  await page.keyboard.press("Control+,");
  await expect(first).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.locator("#panel-sync")).toBeVisible();
});

test.describe("compact Settings", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("the summary and example follow real preferences, Back restores focus", async ({ page }) => {
    await openNotebook(page);
    await page.keyboard.press("Control+,");
    const appearance = page.locator("[data-settings-tab=settings]");
    await expect(page.locator(".settings-tabs button:visible")).toHaveCount(6);
    await appearance.tap();
    const first = page.locator(".answer-example strong").first();
    const column = (await first.boundingBox()).x;
    await page.getByRole("radio", { name: "Inline" }).tap();
    await page.getByRole("combobox", { name: "Theme" }).selectOption("paper");
    await expect(page.locator("html")).toHaveAttribute("data-app-theme", "paper");
    expect((await first.boundingBox()).x).toBeLessThan(column);
    await expect(page.locator("body")).toHaveClass(/answers-inline/);
    await page.locator("[data-settings-back]").tap();
    await expect(appearance).toBeFocused();
    await expect(appearance).toContainText("Paper · Inline answers");
    const privacy = page.locator("[data-settings-tab=privacy]");
    await privacy.tap();
    await page.locator("[data-setting=lock-minutes]").selectOption("15");
    await expect(page.locator("[data-lock-example]")).toContainText("10:15");
    await page.keyboard.press("Escape");
    await expect(privacy).toBeFocused();
    await expect(privacy).toContainText("15 minutes");
    await page.locator("[data-settings-tab=data]").tap();
    await page.locator("[data-action=ask-reset]").tap();
    await expect(page.locator("[data-action=cancel-reset]")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.locator("[data-action=ask-reset]")).toBeFocused();
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await expect(page.locator("[data-settings]")).toBeHidden();
    await page.reload();
    await expect(page.locator("body")).toHaveClass(/answers-inline/);
    await expect(page.locator("[data-setting=lock-minutes]")).toHaveValue("15");
  });

  test("short landscape and keyboard insets leave Back and the field visible", async ({ page }) => {
    await openNotebook(page);
    await page.setViewportSize({ width: 844, height: 390 });
    await page.keyboard.press("Control+,");
    await page.locator("[data-settings-tab=about]").tap();
    await page.getByText("Keyboard shortcuts", { exact: true }).tap();
    const search = page.locator("[data-shortcut-search]");
    await search.fill("copy");
    await page.evaluate(() => {
      document.documentElement.style.setProperty("--vv-top", "18px");
      for (const [key, value] of Object.entries({ kb: 188, sal: 48, sar: 48, sab: 18 })) {
        document.body.style.setProperty(`--${key}`, `${value}px`);
      }
    });
    await expect(search).toBeFocused();
    const back = page.locator("[data-settings-back]");
    await expect(back).toBeVisible();
    const box = await search.boundingBox();
    expect(box.y + box.height).toBeLessThanOrEqual(390 - 188 - 18);
    expect((await back.boundingBox()).x).toBeGreaterThanOrEqual(48);
    await back.tap();
    await expect(page.locator("[data-settings-tab=about]")).toBeFocused();
  });

  test("Sync scrolls past devices to every action with the header fixed", async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 553 });
    await page.goto("/app/?syncCard=devices");
    const panel = page.locator("#panel-sync");
    const back = page.locator("[data-settings-back]");
    await expect(back).toBeVisible();
    const header = await back.boundingBox();
    for (const name of ["Add a phone or computer", "Sync now", "Turn sync off"]) {
      const button = panel.getByRole("button", { name, exact: true });
      await button.scrollIntoViewIfNeeded();
      await expect(button).toBeInViewport({ ratio: 1 });
      await button.tap({ trial: true });
    }
    expect(await panel.evaluate(node => node.scrollTop)).toBeGreaterThan(0);
    expect(await back.boundingBox()).toEqual(header);
    await back.tap();
    await expect(page.locator("[data-settings-tab=sync]")).toBeFocused();
  });
});
