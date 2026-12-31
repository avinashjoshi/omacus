import { test, expect } from "@playwright/test";

async function open(page, text) {
  await page.addInitScript(text => {
    localStorage.setItem("omacus:index", JSON.stringify({ active: "market", order: ["market"], seeded: true }));
    localStorage.setItem("omacus:page:market", text);
    localStorage.setItem("omacus:rates", JSON.stringify({ rates: { USD: 1 }, at: Date.now() }));
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async text => { window.copied = text; } } });
  }, text);
  await page.goto("/app/");
  await page.locator("[data-loading]").waitFor({ state: "detached" });
  await page.locator(".res:not(.stale)").first().waitFor();
  await page.evaluate(async () => {
    await document.fonts.ready;
    const { EditorView } = await import("./editor.js");
    window.editor = EditorView.findFromDOM(document.querySelector(".cm-content"));
    editor.focus();
    editor.dispatch({ selection: { anchor: editor.state.doc.length }, scrollIntoView: true });
  });
}

const edges = page => page.locator(".res b").evaluateAll(nodes => nodes.map(n => n.getBoundingClientRect().right));

test("the left-anchored answer column stays put through edits, wide resizes and Inline", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await open(page, "# Market\n18 * 24\n12 + 5");
  const start = (await page.locator(".cm-line").first().boundingBox()).x;
  const column = await edges(page);
  expect(column).toEqual([start + 832, start + 832]);
  await page.keyboard.insertText("00");
  await expect(page.locator(".res").last()).toHaveText("512");
  await page.setViewportSize({ width: 1920, height: 900 });
  expect(await edges(page)).toEqual(column);
  await page.keyboard.press("Control+\\");
  expect((await edges(page))[0]).toBeLessThan(start + 200);
  await page.keyboard.press("Control+\\");
  expect(await edges(page)).toEqual(column);
  await expect(page.locator(".cm-content")).toBeFocused();
});

test("the toolbar keeps the page identifiable without moving the scrolled notebook", async ({ page }) => {
  await open(page, "# Market\n" + "18 * 24\n".repeat(60) + "12 + 5");
  const title = page.locator("[data-title]");
  await expect(title).toBeVisible();
  await expect(title).toHaveText("Market");
  await expect(page.locator(".sync-chip")).toHaveAttribute("data-ready", "1");
  const position = () => page.evaluate(() => ({
    scroll: editor.scrollDOM.scrollTop,
    top: editor.scrollDOM.getBoundingClientRect().top,
    left: document.querySelector("[data-title]").getBoundingClientRect().left,
    menu: document.querySelector("[data-menu-button]").getBoundingClientRect().right,
    caret: editor.state.selection.main.head,
  }));
  const before = await position();
  expect(before.scroll).toBeGreaterThan(0);
  await page.evaluate(() => {
    document.querySelector(".sync-setup").hidden = true;
    const status = document.querySelector(".sync-chip");
    status.hidden = false;
    status.textContent = "Device waiting";
  });
  expect(await position()).toEqual(before);
  await page.evaluate(() => { editor.scrollDOM.scrollTop = 0; });
  await expect(title).toBeHidden();
  await page.keyboard.press("Control+b");
  await expect(title).toBeVisible();
});

test("the tablet drawer leaves the editor and saved desktop width alone", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("omacus:sidew", "344"));
  await open(page, "# Market\n18 * 24");
  const side = page.locator(".side");
  await expect(side).toHaveCSS("width", "344px");
  await page.setViewportSize({ width: 820, height: 900 });
  await expect(side).toHaveCSS("width", "52px");
  const before = await page.locator(".sheet").boundingBox();
  await page.keyboard.press("Control+b");
  await expect(page.locator(".side-row[aria-current=true]")).toBeInViewport();
  expect(await page.locator(".sheet").boundingBox()).toEqual(before);
  await page.keyboard.press("Escape");
  await expect(side).toHaveCSS("width", "52px");
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(side).toHaveCSS("width", "344px");
  await page.keyboard.press("Control+b");
  await page.setViewportSize({ width: 390, height: 720 });
  await expect(page.locator(".side-body")).toHaveJSProperty("inert", true);
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(side).toHaveCSS("width", "52px");
  await page.keyboard.insertText(" + 1");
  await expect(page.locator(".res")).toHaveText("433");
});

test.describe("touch notebook", () => {
  test.use({ viewport: { width: 320, height: 568 }, hasTouch: true, isMobile: true });
  const value = "-1,267,650,600,228,229,401,496,703,205,376 kg";

  test("the whole signed number and unit belong to one row without displacing the next", async ({ page }) => {
    const text = "# Market\n-2 ^ 100 kg\n18 * 24";
    await open(page, text);
    const answers = page.locator(".res");
    await expect(answers).toHaveText([value, "432"]);
    for (const inline of [false, true]) {
      if (inline) await page.keyboard.press("Control+\\");
      const layout = await page.evaluate(() => {
        const [first, second] = document.querySelectorAll(".res");
        const number = first.querySelector("b");
        const box = first.getBoundingClientRect();
        return {
          wrapped: box.height > parseFloat(getComputedStyle(first).lineHeight) * 1.5,
          fits: number.scrollWidth <= number.clientWidth + 1 && box.left >= 0 && box.right <= innerWidth,
          next: second.getBoundingClientRect().top >= box.bottom - 1 && second.getBoundingClientRect().right <= innerWidth,
          overflow: editor.scrollDOM.scrollWidth - editor.scrollDOM.clientWidth,
        };
      });
      expect(layout).toEqual({ wrapped: true, fits: true, next: true, overflow: 0 });
    }
    await answers.first().tap();
    await expect.poll(() => page.evaluate(() => window.copied)).toBe(value);
    expect(await page.evaluate(() => editor.state.doc.toString())).toBe(text);
  });

  test("panning to a lower line does not lose keyboard mode, caret or current answer", async ({ page }) => {
    await open(page, "# Market\n" + "18 * 24\n".repeat(50) + "-2 ^ 100 kg");
    await page.evaluate(() => {
      Object.defineProperties(visualViewport, {
        height: { configurable: true, value: 270 },
        offsetTop: { configurable: true, value: 256 },
      });
      visualViewport.dispatchEvent(new Event("resize"));
    });
    const copy = page.locator("[data-line-copy]");
    await expect(copy).toBeVisible();
    await expect(copy).toHaveText(value);
    await expect.poll(() => page.evaluate(() => {
      const caret = editor.coordsAtPos(editor.state.selection.main.head);
      const tools = document.querySelector(".line-tools").getBoundingClientRect();
      return !!caret && caret.top >= editor.scrollDOM.getBoundingClientRect().top - 1 &&
        caret.bottom <= tools.top + 1 && tools.bottom <= visualViewport.offsetTop + visualViewport.height + 1;
    })).toBe(true);
    await copy.tap();
    await expect.poll(() => page.evaluate(() => window.copied)).toBe(value);
    await expect(page.locator(".cm-content")).toBeFocused();
  });

  test("only a reported gap splits the notebook, and rotation keeps the edit", async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "Viewport segment emulation uses Chromium DevTools");
    await open(page, "# Market\n18 * 24");
    const session = await page.context().newCDPSession(page);
    const span = (width, height, orientation, offset, maskLength) => session.send("Emulation.setDeviceMetricsOverride", {
      width, height, screenWidth: width, screenHeight: height, mobile: true, deviceScaleFactor: 1,
      displayFeature: { orientation, offset, maskLength }, devicePosture: { type: "folded" },
    });
    await span(1114, 720, "vertical", 500, 34);
    await expect(page.locator(".side")).toHaveCSS("width", "500px");
    expect((await page.locator(".sheet").boundingBox()).x).toBe(534);
    await span(720, 1114, "horizontal", 540, 34);
    await expect(page.locator(".sheet")).toHaveCSS("height", "540px");
    await span(1080, 720, "vertical", 540, 0);
    await expect(page.locator(".side")).toHaveCSS("width", "280px");
    await page.keyboard.insertText(" + 1");
    await expect(page.locator(".res:not(.stale)")).toHaveText("433");
    await page.keyboard.press("Control+z");
    await expect(page.locator(".res:not(.stale)")).toHaveText("432");
  });
});
