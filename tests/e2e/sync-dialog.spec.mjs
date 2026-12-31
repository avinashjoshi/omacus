// Settings, which holds Sync, keeps Tab inside and sends Esc back to the opener.
import { expect, test } from "@playwright/test";

test("settings traps focus and escape returns to the opener", async ({ page }) => {
  await page.goto("/app/", { waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-loading]", { state: "detached" });
  const opener = page.locator("[data-action='settings']:visible");
  await opener.click();
  const dialog = page.locator("[data-settings]");
  await expect(dialog).toBeVisible();
  await expect.poll(() => page.evaluate(() => {
    const card = document.querySelector(".settings-card");
    return !!(card && card.contains(document.activeElement));
  })).toBe(true);

  const scrim = page.locator("button.settings-scrim");
  await expect(scrim).toHaveAttribute("tabindex", "-1");
  await expect(scrim).toHaveAttribute("aria-hidden", "true");

  async function focusStaysInDialog() {
    return page.evaluate(() => {
      const active = document.activeElement;
      const card = document.querySelector(".settings-card");
      return {
        inDialog: !!(card && card.contains(active)),
        scrim: !!(active && active.classList && active.classList.contains("settings-scrim")),
      };
    });
  }
  for (let i = 0; i < 40; i += 1) {
    await page.keyboard.press("Tab");
    const where = await focusStaysInDialog();
    expect(where.scrim).toBe(false);
    expect(where.inDialog).toBe(true);
  }
  for (let i = 0; i < 40; i += 1) {
    await page.keyboard.press("Shift+Tab");
    const where = await focusStaysInDialog();
    expect(where.scrim).toBe(false);
    expect(where.inDialog).toBe(true);
  }

  const box = await scrim.boundingBox();
  expect(box).toBeTruthy();
  // The top bar sits above the backdrop. A click in the lower corner still closes Settings.
  await page.mouse.click(box.x + 8, box.y + box.height - 8);
  await expect(dialog).toBeHidden();
  await opener.click();
  await expect(dialog).toBeVisible();

  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(opener).toBeFocused();
});

async function openSync(page) {
  await page.goto("/app/", { waitUntil: "domcontentloaded" });
  await page.waitForSelector("[data-loading]", { state: "detached" });
  await page.locator("[data-action='settings']:visible").click();
  await page.locator("[data-settings-tab='sync']").click();
  const setup = page.getByRole("button", { name: "Set up sync" });
  if (await setup.count()) await setup.click();
}

test("an invite error sits on the invite field", async ({ page }) => {
  await openSync(page);
  await page.getByRole("button", { name: "This is my first device" }).click();
  await page.getByRole("button", { name: "Continue" }).click();
  const field = page.locator("[data-access-code]");
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await expect(field).toHaveAttribute("aria-describedby", "sync-field-error");
  await expect(page.locator("#sync-field-error")).toHaveText("Type the invite code you were given.");
  expect(await page.evaluate(() => {
    const input = document.querySelector("[data-access-code]");
    const error = document.getElementById("sync-field-error");
    return input.compareDocumentPosition(error) & Node.DOCUMENT_POSITION_FOLLOWING;
  })).toBeTruthy();
});

test("a join error sits on the join field", async ({ page }) => {
  await openSync(page);
  await page.getByRole("button", { name: "My pages already sync on another device" }).click();
  await page.locator("[data-join-code]").fill("nope");
  await page.getByRole("button", { name: "Join" }).click();
  const field = page.locator("[data-join-code]");
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await expect(field).toHaveAttribute("aria-describedby", "sync-field-error");
  await expect(page.locator("#sync-field-error")).toBeVisible();
  await expect(page.locator(".sync-label + .sync-err")).toHaveCount(0);
});

test("a recovery error sits on the words field", async ({ page }) => {
  await openSync(page);
  await page.getByRole("button", { name: "My pages already sync on another device" }).click();
  await page.getByRole("button", { name: "Use recovery words →" }).click();
  await page.getByRole("button", { name: "Open my pages" }).click();
  const field = page.getByRole("textbox", { name: "Recovery words" });
  await expect(page.locator("label[for='sync-recovery-words']")).toHaveText("Recovery words");
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await expect(field).toHaveAttribute("aria-describedby", "sync-field-error");
  await expect(field).toHaveAttribute("autocorrect", "off");
  await expect(field).toHaveAttribute("autocapitalize", "none");
  await expect(field).toHaveAttribute("spellcheck", "false");
  await expect(field).toHaveAttribute("autocomplete", "off");
  const text = "That's 0 words. Recovery words are 12.";
  await expect(page.locator("#sync-field-error")).toHaveText(text);
  await expect(page.locator("[data-sync-phrase]")).toHaveText("");
  await expect(page.getByText(text)).toHaveCount(1);
  await expect(page.locator("[data-sync-note]")).toHaveCount(0);
});

test("direct setup offers all three paths and returns to the previous task", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 664 });
  await page.goto("/app/?sync=1");
  const panel = page.locator("#panel-sync");
  await expect(panel.getByRole("button", { name: /Set up sync.*invite/ })).toBeVisible();
  await expect(panel.getByRole("button", { name: /Join with a code/ })).toBeVisible();
  await panel.getByRole("button", { name: /Use recovery words/ }).click();
  await expect(panel.locator("textarea")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(panel.getByRole("heading", { name: "How sync works" })).toBeVisible();
  await panel.getByRole("button", { name: /Join with a code/ }).click();
  await panel.locator("[data-join-code]").fill("invalid");
  await page.keyboard.press("Enter");
  await expect(panel.locator("#sync-field-error")).toBeVisible();
  await panel.getByRole("button", { name: /Use recovery words/ }).click();
  await page.locator("[data-settings-back]").click();
  await expect(panel.locator("[data-join-code]")).toHaveValue("invalid");
  await expect(panel.locator("[data-join-code]")).toBeFocused();
  await page.locator("[data-settings-back]").click();
  await expect(panel.getByRole("heading", { name: "How sync works" })).toBeVisible();
});

test("the first key after leaving recovery lands at the notebook caret", async ({ page }) => {
  await page.goto("/app/");
  await expect(page.locator("[data-sync-status]")).toHaveAttribute("data-ready", "1");
  const editor = page.locator(".cm-content");
  await editor.focus();
  await page.keyboard.press("Control+a");
  await page.keyboard.insertText("12 + 34");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Control+,");
  await page.keyboard.press("ArrowDown");
  await page.locator("#panel-sync").getByRole("button", { name: /Use recovery words/ }).click();
  await expect(page.locator("#sync-recovery-words")).toBeFocused();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(editor).toBeFocused();
  await page.keyboard.insertText("5");
  await expect(editor.locator(".cm-line").first()).toContainText("12 + 354");
});

test("one short pane keeps actions above a long list and returns to the right device", async ({ page }) => {
  await page.route("**/app/sync.js", async route => {
    const response = await route.fetch();
    const body = (await response.text()).replace('id: "phone", name: "Harbor phone", self: false },',
      `id: "phone", name: "Harbor phone", self: false },
       ...Array.from({ length: 20 }, (_, i) => ({ id: "desk" + i, name: "Workshop " + i, self: false })),`);
    await route.fulfill({ response, body });
  });
  await page.setViewportSize({ width: 844, height: 390 });
  await page.goto("/app/?syncCard=devices");
  const panel = page.locator("#panel-sync");
  const back = page.locator("[data-settings-back]");
  await expect(back).toBeVisible();
  const header = await back.boundingBox();
  await expect(panel.locator("[data-sync-now]")).toBeInViewport({ ratio: 1 });
  await expect(panel.locator("[data-sync-add]")).toBeInViewport({ ratio: 1 });
  await expect(panel.locator(".sync-device")).toHaveCount(22);
  await expect(panel.locator("[data-self] [data-device-action=remove]")).toHaveCount(0);
  const remote = panel.getByRole("group", { name: "Workshop 19" });
  const remove = remote.getByRole("button", { name: "Remove" });
  await remove.click();
  await expect(panel.getByRole("heading", { name: "Remove Workshop 19?" })).toBeInViewport();
  await page.keyboard.press("Escape");
  await expect(remove).toBeFocused();
  await expect(remove).toBeInViewport({ ratio: 1 });
  await remote.getByRole("button", { name: "Rename" }).click();
  const field = remote.getByRole("textbox");
  await field.fill("Window desk");
  await page.setViewportSize({ width: 320, height: 568 });
  await expect(field).toBeFocused();
  await field.press("Enter");
  await expect(panel.getByRole("group", { name: "Window desk" }).getByRole("button", { name: "Rename" })).toBeFocused();
  await expect(panel.getByRole("group", { name: "Workshop 18" })).toBeVisible();
  await page.setViewportSize({ width: 844, height: 390 });
  await panel.getByRole("button", { name: "Turn sync off" }).click();
  await expect(panel.getByRole("heading", { name: /Turn sync off on this/ })).toBeVisible();
  await back.click();
  await expect(panel.locator("[data-sync-add]")).toBeVisible();
  expect(await back.boundingBox()).toEqual(header);
  expect(await panel.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
});
