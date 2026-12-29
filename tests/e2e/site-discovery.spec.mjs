import { test, expect } from "@playwright/test";

const guide = "/guides/soulver-numi-alternative/";

test.describe("public calculator pages", () => {
  test.use({ viewport: { width: 320, height: 667 }, hasTouch: true, isMobile: true });

  test("the phone menu fits and reaches the downloads", async ({ page }) => {
    await page.goto(guide);
    const menu = page.getByRole("button", { name: "Menu", exact: true });
    await expect(menu).toBeInViewport({ ratio: 1 });
    await menu.tap();
    await page.locator(".nav-phone-download").tap();
    await expect(page).toHaveURL(/\/download\/$/);
    await expect(page.locator("#linux")).toBeVisible();
  });

  test.describe("without JavaScript", () => {
    test.use({ javaScriptEnabled: false });

    test("the answers, comparison and examples are readable", async ({ page }) => {
      await page.goto("/");
      await expect(page.locator(".faq")).toHaveCSS("opacity", "1");
      await expect(page.locator(".faq")).toContainText("invite-only");
      await page.locator(`.try-links a[href="${guide}"]`).click();
      await expect(page.locator("#compare")).toBeVisible();
      await expect(page.locator(".sheet-lines .res").last()).toHaveText("$540");
      await page.locator('article a[href="/use-cases/#event"]').click();
      await expect(page.locator("#event")).toBeInViewport();
      await expect(page.locator(".open-sheet").first()).toBeVisible();
      await expect(page.locator(".nav-download")).toBeVisible();
    });
  });
});

for (const [path, title, answer] of [
  [guide, "Mural quote", "$540"],
  ["/use-cases/", "Print workshop", "$48"],
  ["/use-cases/", "My monthly budget", "$900"],
]) {
  test(`${title} opens with the displayed answer in the calculator`, async ({ page }) => {
    await page.goto(path);
    const open = page.getByRole("link", { name: `Open in the web app: ${title}` });
    const link = new URL(await open.getAttribute("href"));
    expect(link.origin + link.pathname + link.search).toBe("https://app.omacus.com/");
    expect(link.hash).toMatch(/^#v1\./);
    const example = page.locator(".sheet-card").filter({ has: open });
    const answers = (await example.locator(".res").allTextContents()).filter(Boolean);
    expect(answers.at(-1)).toBe(answer);
    await page.route("https://open.er-api.com/**", route => route.abort());
    await page.goto(`/app/${link.hash}`);
    await expect(page.locator("[data-shared]")).toBeVisible();
    await expect(page.locator(".cm-content")).toContainText(title);
    await expect(page.locator(".cm-line .res:not(.stale)")).toHaveText(answers);
  });
}
