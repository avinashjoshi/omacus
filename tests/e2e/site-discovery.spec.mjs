import { test, expect } from "@playwright/test";

const examples = [
  ["quote", "Mural quote", "$540"],
  ["event", "Print workshop", "$48"],
  ["budget", "My monthly budget", "$900"],
];

test.describe("public calculator pages", () => {
  test.use({ viewport: { width: 320, height: 667 }, hasTouch: true, isMobile: true });

  test("the phone menu fits and reaches the downloads", async ({ page }) => {
    await page.goto("/use-cases/");
    const menu = page.getByRole("button", { name: "Menu", exact: true });
    await expect(menu).toBeInViewport({ ratio: 1 });
    await menu.tap();
    await page.locator(".nav-phone-download").tap();
    await expect(page).toHaveURL(/\/download\/$/);
    await expect(page.locator("#linux")).toBeVisible();
  });

  test.describe("without JavaScript", () => {
    test.use({ javaScriptEnabled: false });

    test("mobile previews lead to availability and a working web option", async ({ page }) => {
      await page.goto("/");
      await page.locator('.hero a[href="#mobile"]').click();
      await expect(page.locator("#mobile h2")).toBeInViewport();
      await page.locator('#mobile a[href="/download/#mobile"]').click();
      await expect(page.locator("#mobile .web-app-link")).toBeInViewport();
      await expect(page.locator("#mobile .web-app-link")).toHaveAttribute("href", "https://app.omacus.com");
      await expect(page.locator("#mobile")).toContainText("TestFlight");
      await expect(page.locator("#mobile")).toContainText("Android");
    });

    for (const [section, title, answer] of examples) {
      test(`the homepage leads directly to ${title} and its answer`, async ({ page }) => {
        await page.goto("/");
        await expect(page.locator(".faq")).toHaveCSS("opacity", "1");
        await expect(page.locator(".faq")).toContainText("invite-only");
        await page.locator(`.try-links a[href="/use-cases/#${section}"]`).click();
        await expect(page.locator(`#${section}`)).toBeInViewport();
        const example = page.locator(".sheet-card").filter({ hasText: title });
        await expect(example.locator(".open-sheet")).toBeInViewport();
        await expect(example.locator(".res").last()).toHaveText(answer);
        await expect(example.locator(".res").last()).toBeInViewport({ ratio: 1 });
        await expect(page.locator(".nav-download")).toBeVisible();
      });
    }
  });
});

test("an iPad requesting the desktop site isn't offered a Mac installer as its system", async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperties(navigator, {
      userAgentData: { value: undefined },
      userAgent: { value: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15) AppleWebKit/605.1.15" },
      platform: { value: "MacIntel" },
      maxTouchPoints: { value: 5 },
    });
  });
  await page.goto("/download/");
  await expect(page.locator(".yours-tag")).toHaveCount(0);
  await expect(page.locator("#mac a[data-arch]")).toHaveCount(2);
});

for (const [section, title, answer] of examples) {
  test(`${title} opens with the displayed answer in the calculator`, async ({ page }) => {
    await page.goto("/guides/");
    await page.locator(`article a[href="/use-cases/#${section}"]`).click();
    await expect(page.locator(`#${section}`)).toBeInViewport();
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
