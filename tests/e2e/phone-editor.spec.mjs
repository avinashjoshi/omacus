import { test, expect } from "@playwright/test";

test.use({ viewport: { width: 320, height: 667 }, hasTouch: true, isMobile: true });

async function open(page, text) {
  await page.addInitScript(text => {
    if (localStorage.getItem("omacus:index")) return;
    localStorage.setItem("omacus:index", JSON.stringify({
      active: "trip", order: ["trip", "prices"], handles: { trip: "trip", prices: "prices" }, seeded: true,
    }));
    localStorage.setItem("omacus:page:trip", text);
    localStorage.setItem("omacus:page:prices", "# Prices\nticket = 7");
    localStorage.setItem("omacus:rates", JSON.stringify({ rates: { USD: 1, EUR: 0.92 }, at: Date.now() }));
  }, text);
  await page.goto("/app/");
  await page.locator("[data-loading]").waitFor({ state: "detached" });
  await expect(page.locator("[data-title]")).toHaveText("Trip Budget");
}

async function caret(page, number) {
  await page.evaluate(async n => {
    const { EditorView } = await import("./editor.js");
    const view = EditorView.findFromDOM(document.querySelector(".cm-content"));
    view.focus();
    view.dispatch({ selection: { anchor: view.state.doc.line(n).to }, scrollIntoView: true });
  }, number);
}

async function documentText(page) {
  return page.evaluate(async () => {
    const { EditorView } = await import("./editor.js");
    return EditorView.findFromDOM(document.querySelector(".cm-content")).state.doc.toString();
  });
}

async function keyboard(page, scale = 1) {
  await page.evaluate(scale => {
    Object.defineProperties(visualViewport, {
      height: { configurable: true, value: innerHeight - 291 },
      scale: { configurable: true, value: scale },
    });
    visualViewport.dispatchEvent(new Event("resize"));
  }, scale);
}

test("the first tap is not mistaken for a recent long press", async ({ page }) => {
  await open(page, "# Trip Budget\n3 + 4");
  const accepted = await page.locator(".cm-content").evaluate(editor => {
    const original = performance.now;
    performance.now = () => 200;
    try {
      return editor.dispatchEvent(new Event("touchend", { bubbles: true, cancelable: true }));
    } finally {
      performance.now = original;
    }
  });
  expect(accepted).toBe(true);
});

test("the first line takes a tap on the first frame after picking a page", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await open(page, "# Trip Budget\n6 + 5");
  const pages = page.locator(".sheets-toggle");
  const transition = () => page.locator("#side").evaluate(side => getComputedStyle(side).transition);
  await pages.tap();
  const opening = await transition();
  await page.locator("[data-sheets]").evaluate(list => {
    window.firstFrame = new Promise(resolve => {
      list.addEventListener("click", () => requestAnimationFrame(() => {
        const line = document.querySelector(".cm-line");
        const box = line.getBoundingClientRect();
        const x = box.left + 6;
        const y = box.top + box.height / 2;
        resolve({
          x, y, text: line.textContent,
          hit: line.contains(document.elementFromPoint(x, y)),
          editing: !!document.activeElement.closest(".cm-editor"),
        });
      }), { once: true });
    });
  });
  await page.locator('[data-id="prices"] .side-name').tap();
  const first = await page.evaluate(() => window.firstFrame);
  expect(first).toMatchObject({ text: "# Prices", hit: true, editing: false });
  await page.touchscreen.tap(first.x, first.y);
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.press("End");
  await page.keyboard.insertText(" today");
  expect(await documentText(page)).toBe("# Prices today\nticket = 7");
  await expect(page.locator(".cm-line .res:not(.stale)")).toHaveText("7");
  await pages.tap();
  await expect(page.locator('[data-id="prices"][aria-current=true]')).toBeInViewport();
  expect(await transition()).toBe(opening);
});

test("Escape before the rename field's selectionchange keeps the next edit in place", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const text = "# Trip Budget\nfare = 12\n3 * fare";
  await open(page, text);
  await expect(page.locator(".res").last()).toHaveText("36");
  await caret(page, 3);
  await page.keyboard.press("Shift+ArrowLeft");
  await page.locator("[data-menu-button]").tap();
  await expect(page.locator(".cm-editor")).not.toHaveClass(/cm-focused/);
  await page.evaluate(() => {
    window.addEventListener("click", () => {
      document.activeElement.dispatchEvent(new KeyboardEvent("keydown", {
        key: "Escape", bubbles: true, cancelable: true,
      }));
    }, { once: true });
  });
  await page.getByRole("menuitem", { name: "Rename variable" }).tap();
  await expect(page.locator(".cm-content")).toBeFocused();
  expect(await page.evaluate(() => getSelection().toString())).toBe("e");
  await page.keyboard.press("m");
  expect(await documentText(page)).toBe("# Trip Budget\nfare = 12\n3 * farm");
});

test("typing between offscreen lines preserves both ends of a page, including on reload", async ({ page }) => {
  const lines = Array.from({ length: 140 }, (_, i) => `// Stop ${i}`);
  lines[0] = "# Trip Budget";
  lines[69] = "fare = 10 + 2";
  lines[70] = "fare * 2";
  lines[139] = "// Café — return";
  await open(page, lines.join("\n"));
  await caret(page, 70);
  await expect(page.locator(".cm-line").filter({ hasText: "fare = 10" }).locator(".res")).toHaveText("12");
  expect(await page.locator(".cm-line").count()).toBeLessThan(lines.length);
  await page.keyboard.press("5");
  lines[69] += "5";
  await expect(page.locator(".cm-line").filter({ hasText: "fare * 2" }).locator(".res:not(.stale)")).toHaveText("70");
  expect(await documentText(page)).toBe(lines.join("\n"));
  await expect.poll(() => page.evaluate(async () => (await import("./store.js")).get("page:trip"))).toBe(lines.join("\n"));
  await page.evaluate(async () => (await import("./store.js")).drained());
  await page.reload();
  await expect(page.locator("[data-title]")).toHaveText("Trip Budget");
  expect(await documentText(page)).toBe(lines.join("\n"));
});

test("the keyboard row follows the caret, copies the answer and returns to reading", async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async value => { window.copied = value; } } });
  });
  await open(page, "# Trip Budget\ncost = 3 + 5\ncost * 2");
  const tools = page.locator("[data-line-tools]");
  const copy = tools.locator("[data-line-copy]");
  const prev = tools.getByRole("button", { name: "Previous line" });
  const next = tools.getByRole("button", { name: "Next line" });
  await expect(tools).toBeHidden();
  await page.locator(".cm-line").first().tap({ position: { x: 12, y: 12 } });
  await expect(page.locator(".cm-content")).toBeFocused();
  await expect(tools).toBeHidden();
  await keyboard(page, 2);
  await expect(tools).toBeHidden();
  await keyboard(page);
  await expect(prev).toBeDisabled();
  await expect(copy).toBeHidden();
  await next.tap();
  await expect(copy).toHaveText("8");
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.press("0");
  await expect(copy).toHaveText("53");
  await next.tap();
  await expect(copy).toHaveText("106");
  await expect(next).toBeDisabled();
  const bar = await tools.boundingBox();
  expect(bar.x + bar.width).toBeLessThanOrEqual(320);
  expect(bar.y + bar.height).toBeCloseTo(667 - 291, 0);
  const scroller = await page.locator(".cm-scroller").boundingBox();
  expect(scroller.y + scroller.height).toBeLessThanOrEqual(bar.y);
  for (const button of await tools.getByRole("button").all()) {
    const box = await button.boundingBox();
    expect(box.height).toBeGreaterThanOrEqual(44);
    expect(box.width).toBeGreaterThanOrEqual(44);
  }
  await copy.tap();
  expect(await page.evaluate(() => window.copied)).toBe("106");
  await expect(page.locator(".cm-content")).toBeFocused();
  await prev.tap();
  await expect(copy).toHaveText("53");
  await tools.getByRole("button", { name: "Done" }).tap();
  await expect(page.locator(".cm-content")).not.toBeFocused();
  await expect(tools).toBeHidden();
  expect(await documentText(page)).toBe("# Trip Budget\ncost = 3 + 50\ncost * 2");
});

test("the keyboard cannot copy an outdated answer while its replacement is in flight", async ({ page }) => {
  await page.addInitScript(() => {
    const post = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function (job, ...args) {
      if (job.type === "sheet" && job.text.includes("cost = 29")) {
        window.resume = () => post.call(this, job, ...args);
      } else {
        post.call(this, job, ...args);
      }
    };
  });
  await open(page, "# Trip Budget\ncost = 2\ncost * 3");
  await caret(page, 2);
  await keyboard(page);
  const copy = page.locator("[data-line-copy]");
  await expect(copy).toHaveText("2");
  await page.keyboard.press("9");
  await page.waitForFunction(() => !!window.resume);
  await page.getByRole("button", { name: "Next line" }).tap();
  await expect(page.locator(".cm-line .res.stale")).toHaveText("6");
  await expect(copy).toBeHidden();
  await page.evaluate(() => window.resume());
  await expect(copy).toHaveText("87");
});

test("syntax follows inserted rows and changes to the set of defined names", async ({ page }) => {
  await open(page, "# Trip Budget\nticket = 6\nticket * 2\n// Return");
  const variable = page.locator(".cm-line .t-var");
  await expect(variable).toHaveText("ticket");
  await caret(page, 2);
  await page.keyboard.press("Enter");
  await page.keyboard.insertText("15 + 4");
  await expect(page.locator(".cm-line").nth(2).locator(".t-num")).toHaveText(["15", "4"]);
  await expect(page.locator(".cm-line").nth(3).locator(".t-var")).toHaveText("ticket");
  await caret(page, 2);
  await page.keyboard.press("Shift+Home");
  await page.keyboard.press("Backspace");
  await expect(variable).toHaveCount(0);
  await expect(page.locator(".cm-line .t-def")).toHaveCount(0);
  await expect(page.locator(".cm-line .t-com").last()).toHaveText("// Return");
});

test("typing in the body keeps the page list in place; editing the heading updates it", async ({ page }) => {
  await open(page, "# Trip Budget\n4 + 2");
  await expect(page.locator(".sync-chip")).toHaveAttribute("data-ready", "1");
  await caret(page, 2);
  const other = await page.locator('[data-id="prices"] .side-name').elementHandle();
  await page.keyboard.press("0");
  await expect(page.locator(".cm-line .res")).toHaveText("24");
  expect(await other.evaluate(node => node.isConnected)).toBe(true);
  await caret(page, 1);
  await page.keyboard.press("s");
  await expect(page.locator("[data-title]")).toHaveText("Trip Budgets");
  await page.locator(".sheets-toggle").tap();
  await expect(page.locator('[data-id="trip"] .side-name')).toHaveText("Trip Budgets");
});

for (const mode of ["worker", "no worker", "URL fallback"]) {
  test(`adding and removing the last page reference refreshes answers (${mode})`, async ({ page }) => {
    await page.addInitScript(mode => {
      if (mode === "no worker") {
        window.Worker = undefined;
        return;
      }
      window.jobs = [];
      window.Worker = class extends Worker {
        postMessage(job, ...rest) {
          if (job.type === "init") {
            const compiled = job.wasm instanceof WebAssembly.Module;
            if (mode === "URL fallback" && compiled) throw new DOMException("Unsupported", "DataCloneError");
            window.compiled = compiled;
          }
          if (job.type === "sheet") window.jobs.push(!!job.pages);
          super.postMessage(job, ...rest);
        }
      };
    }, mode);
    const openPage = async id => {
      await page.locator(".sheets-toggle").tap();
      await page.locator(`[data-id="${id}"] .side-name`).tap();
    };
    const replace = async (source, answer) => {
      await page.locator(".cm-content").focus();
      await page.keyboard.press("Control+a");
      await page.keyboard.insertText(source);
      await expect(page.locator(".cm-line .res:not(.stale)")).toHaveText(answer);
    };
    await open(page, "# Trip Budget\n5 + 6");
    await expect(page.locator(".cm-line .res")).toHaveText("11");
    if (mode !== "no worker") {
      expect(await page.evaluate(() => window.compiled)).toBe(mode === "worker");
      expect(await page.evaluate(() => window.jobs.at(-1))).toBe(false);
    }
    await replace("# Trip Budget\n@prices.ticket * 2", "14");
    if (mode !== "no worker") expect(await page.evaluate(() => window.jobs.at(-1))).toBe(true);
    await replace("# Trip Budget\n6 + 4", "10");
    if (mode !== "no worker") expect(await page.evaluate(() => window.jobs.at(-1))).toBe(false);
    await openPage("prices");
    await replace("# Prices\nticket = 12", "12");
    await openPage("trip");
    await replace("# Trip Budget\n@prices.ticket * 2", "24");
  });
}
