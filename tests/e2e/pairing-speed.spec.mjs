// The phone that shows an invite code notices a join within a few seconds.
// Screenshots cover the setup screens in light and dark, on a desk and a phone.
// Recovery words are covered before a shot. The words screen has no picture.
import { mkdirSync } from "node:fs";
import { spawn } from "node:child_process";
import { expect, test } from "@playwright/test";
import { includeExistingPages } from "./sync-setup.mjs";

const BOX = "http://127.0.0.1:8798";
const DESKTOP_APP = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) omacus-desktop/1.0";
const SHOTS = process.env.OMACUS_ART || "/opt/cursor/artifacts/screenshots";

function startBox() {
  const child = spawn(process.execPath, ["--import", "./relay/worker/register-cf.mjs", "tests/e2e/relay-box.mjs"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("sync box did not start")), 8000);
    child.stdout.on("data", (buf) => {
      if (String(buf).includes("ready")) {
        clearTimeout(timer);
        resolve();
      }
    });
    child.once("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`sync box exited ${code}`));
    });
  });
  return { child, ready };
}

async function handle(route) {
  const request = route.request();
  const url = new URL(request.url());
  if (!url.pathname.startsWith("/v1/")) {
    await route.continue();
    return;
  }
  const headers = new Headers();
  for (const [key, value] of Object.entries(request.headers())) {
    if (key === "host" || key === "content-length" || key === "connection") continue;
    headers.set(key, value);
  }
  headers.delete("if-none-match");
  const method = request.method();
  const response = await fetch(BOX + url.pathname + url.search, {
    method,
    headers,
    body: method === "GET" || method === "HEAD" ? undefined : request.postDataBuffer(),
  });
  await route.fulfill({
    status: response.status,
    contentType: response.headers.get("content-type") || "application/json",
    body: Buffer.from(await response.arrayBuffer()),
  });
}

async function syncReady(page) {
  await page.waitForFunction(() => typeof globalThis.omacusTurnOnSync === "function");
}

async function expectQuietChip(page) {
  const chip = page.locator(".sync-chip");
  await expect(chip).toBeHidden();
  await expect(chip).not.toHaveText(/Sync paused/);
}

// A phone resize redraws the panel. WebKit can report the words grid before it
// is back inside the panel, so the measure waits until that grid is connected.
async function expectWordsFill(page) {
  let box = null;
  await expect.poll(async () => {
    box = await page.locator(".sync-words-grid").evaluate((grid) => {
      const panel = grid.closest(".sync-panel");
      if (!panel || !grid.isConnected) return null;
      const panelRect = panel.getBoundingClientRect();
      const rect = grid.getBoundingClientRect();
      if (rect.height <= 0 || panelRect.width <= 0) return null;
      return {
        grid: rect.width,
        panel: panelRect.width,
        top: rect.top,
        bottom: rect.bottom,
        height: rect.height,
        view: window.innerHeight,
      };
    }).catch(() => null);
    return box;
  }).not.toBeNull();
  expect(box.height).toBeGreaterThan(0);
  expect(box.grid).toBeGreaterThan(box.panel * 0.9);
  expect(box.top).toBeLessThan(box.view);
  expect(box.bottom).toBeGreaterThan(0);
}

async function theme(page, name) {
  await page.evaluate((value) => {
    document.documentElement.dataset.appTheme = value;
  }, name);
}

async function maskSecrets(page) {
  await page.locator(".sync-word").evaluateAll((nodes) => {
    for (const node of nodes) {
      for (const kid of [...node.childNodes]) {
        if (kid.nodeType === Node.TEXT_NODE && kid.textContent.trim()) kid.textContent = "••••";
      }
    }
  });
}

async function shot(page, name) {
  if (test.info().project.name !== "chromium") return;
  mkdirSync(SHOTS, { recursive: true });
  await maskSecrets(page);
  await page.screenshot({
    path: `${SHOTS}/${name}.png`,
    mask: [page.locator(".sync-qr, .sync-invite-code, .sync-code, [data-access-code], [data-join-code]")],
  });
}

async function expectHomeGaps(page) {
  // The words go by the device. A narrow window on a computer is still a computer.
  const phone = await page.evaluate(() => navigator.userAgentData?.mobile ?? /iPhone|iPod|Android.*Mobile/.test(navigator.userAgent));
  await expect(page.locator(".sync-quiet")).toHaveText(phone ? " · this phone" : " · this computer");
  const gaps = await page.evaluate(() => {
    const box = (node) => node.getBoundingClientRect();
    const name = document.querySelector("[data-sync-set] > input.sync-name");
    const devices = [...document.querySelectorAll(".sync-device")];
    const add = document.querySelector("[data-sync-add]");
    const off = document.querySelector("[data-sync-set] .sync-link.sync-off");
    const now = document.querySelector("[data-sync-now]");
    const sections = document.querySelectorAll("[data-sync-set] > .sync-section");
    const scope = document.querySelector("[data-page-scope]");
    const quiet = document.querySelector(".sync-quiet");
    const title = document.querySelector(".sync-device-name b");
    const text = quiet.firstChild;
    const dotAt = text.textContent.indexOf("·");
    const glyph = (start, end) => {
      const range = document.createRange();
      range.setStart(text, start);
      range.setEnd(text, end);
      return range.getBoundingClientRect();
    };
    const dot = glyph(dotAt, dotAt + 1);
    const rest = glyph(dotAt + 2, dotAt + 6);
    return {
      scopeToActions: box(now).top - box(scope).bottom,
      actionsToList: box(sections[0]).top - box(add).bottom,
      listToName: box(name).top - box(devices.at(-1)).bottom,
      nameToOff: box(off).top - box(name).bottom,
      nowLabel: now.textContent.trim(),
      addLabel: add.textContent.trim(),
      offLabel: off.textContent.trim(),
      under: box(add).top >= box(now).bottom - 1,
      nowToAdd: box(add).left - box(now).right,
      gap: box(add).top - box(now).bottom,
      inset: box(now).left - box(add).left,
      overlap: Math.min(box(add).bottom, box(now).bottom) - Math.max(box(add).top, box(now).top),
      beforeDot: dot.left - box(title).right,
      afterDot: rest.left - dot.right,
      quiet: quiet.textContent,
      whiteSpace: getComputedStyle(quiet).whiteSpace,
    };
  });
  expect(gaps.scopeToActions).toBeGreaterThan(14);
  expect(gaps.scopeToActions).toBeLessThan(22);
  expect(gaps.actionsToList).toBeGreaterThan(14);
  expect(gaps.actionsToList).toBeLessThan(20);
  expect(gaps.listToName).toBeGreaterThan(16);
  expect(gaps.nameToOff).toBeGreaterThan(16);
  expect(gaps.nowLabel).toBe("Sync now");
  expect(gaps.addLabel).toBe("Add a phone or computer");
  expect(gaps.offLabel).toBe("Turn sync off");
  if (gaps.under) {
    expect(gaps.gap).toBeGreaterThan(4);
    expect(gaps.gap).toBeLessThan(20);
    expect(Math.abs(gaps.inset)).toBeLessThan(4);
  } else {
    expect(gaps.nowToAdd).toBeGreaterThan(4);
    expect(gaps.nowToAdd).toBeLessThan(20);
    expect(gaps.overlap).toBeGreaterThan(8);
  }
  expect(gaps.beforeDot).toBeGreaterThan(2);
  expect(gaps.afterDot).toBeGreaterThan(2);
  expect(gaps.quiet).toBe(phone ? " · this phone" : " · this computer");
  expect(gaps.whiteSpace).toBe("pre-wrap");
}

async function expectJoinLayout(page) {
  await expect(page.getByRole("heading", { name: "Join your synced pages" })).toBeVisible();
  await expect(page.getByText("Scan the QR code it shows, or type the code.")).toBeVisible();
  await expect(page.getByPlaceholder("K7QM-4R2P-9HNX")).toBeVisible();
  await expect(page.getByRole("button", { name: "Scan QR code" })).toBeVisible();
  await expect(page.getByText("12 characters · or tap the scan button to scan the QR code")).toBeVisible();
  await expect(page.getByText("Lost your other devices?")).toBeVisible();
  await expect(page.getByRole("button", { name: "Use recovery words" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Join", exact: true })).toBeVisible();
  await expect(page.locator(".sync-panel .sync-links")).toHaveCount(0);
  const layout = await page.evaluate(() => {
    const rect = (node) => {
      const box = node.getBoundingClientRect();
      return { x: box.x, y: box.y, right: box.right, width: box.width, height: box.height };
    };
    return {
      card: rect(document.querySelector(".settings-card")),
      h2: getComputedStyle(document.querySelector(".sync-panel h2")).marginTop,
      input: rect(document.querySelector(".sync-join-input")),
      scan: rect(document.querySelector(".sync-scan")),
      recover: rect(document.querySelector(".sync-recover")),
      back: rect(document.querySelector(".sync-back")),
      heading: rect(document.querySelector(".sync-panel h2")),
      help: rect(document.querySelector(".sync-panel .setting-help")),
      hint: rect(document.querySelector(".sync-hint")),
      name: rect(document.querySelector(".sync-panel input.sync-name:not(.sync-join-input)")),
      join: rect(document.querySelector(".sync-actions .btn.primary")),
    };
  });
  expect(layout.h2).toBe("8px");
  expect(layout.back.y).toBeLessThan(layout.heading.y);
  expect(layout.heading.y).toBeLessThan(layout.help.y);
  expect(layout.help.y).toBeLessThan(layout.input.y);
  expect(layout.input.y).toBeLessThan(layout.hint.y);
  expect(layout.hint.y).toBeLessThan(layout.recover.y);
  expect(layout.recover.y).toBeLessThan(layout.name.y);
  expect(layout.name.y).toBeLessThan(layout.join.y);
  expect(layout.scan.x).toBeGreaterThan(layout.input.x + layout.input.width - 2);
  expect(layout.scan.width).toBeGreaterThan(44);
  expect(layout.scan.width).toBeLessThan(48);
  expect(layout.scan.height).toBeGreaterThan(44);
  expect(layout.scan.height).toBeLessThan(48);
  expect(layout.scan.right).toBeLessThanOrEqual(layout.card.right + 1);
  expect(layout.recover.right).toBeLessThanOrEqual(layout.card.right + 1);
  expect(layout.recover.x).toBeGreaterThanOrEqual(layout.card.x - 1);
}

test("an invite notices a join within 5 seconds", async ({ browser }) => {
  test.setTimeout(240000);
  const box = startBox();
  await box.ready;
  const contexts = [];
  try {
    const minted = await fetch(BOX + "/v1/admin/codes", {
      method: "POST",
      headers: {
        authorization: "Bearer admin-test-key-value",
        "content-type": "application/json",
      },
      body: JSON.stringify({ uses: 5, label: "Harbor", expires: "2099-01-01" }),
    });
    const mintedText = await minted.text();
    if (!minted.ok) throw new Error(`access code ${minted.status} ${mintedText}`);
    const access = JSON.parse(mintedText).code;

    const first = await browser.newContext({
      userAgent: DESKTOP_APP,
      viewport: { width: 1280, height: 800 },
    });
    contexts.push(first);
    await first.route("**/v1/**", handle);
    const phoneA = await first.newPage();

    await phoneA.goto("/app/", { waitUntil: "domcontentloaded" });
    await phoneA.waitForSelector("[data-loading]", { state: "detached" });
    await syncReady(phoneA);
    await expectQuietChip(phoneA);
    await phoneA.getByRole("button", { name: "Turn on sync" }).first().click();
    await expect(phoneA.getByRole("heading", { name: "How sync works" })).toBeVisible();
    await expectQuietChip(phoneA);
    await phoneA.getByRole("button", { name: "Set up sync" }).click();
    await expect(phoneA.getByRole("heading", { name: "Turn on sync" })).toBeVisible();
    await expectQuietChip(phoneA);
    await expect(phoneA.getByText("Start fresh and keep these pages in sync from here.")).toBeVisible();
    await expect(phoneA.getByRole("textbox", { name: "Name this phone or computer" })).toHaveCount(0);
    await shot(phoneA, "sync-choice-desktop-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-choice-desktop-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 390, height: 844 });
    await expect(phoneA.getByRole("heading", { name: "Turn on sync" })).toBeVisible();
    await expect(phoneA.getByText("Join with a code from that phone or computer.")).toBeVisible();
    await shot(phoneA, "sync-choice-phone-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-choice-phone-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 1280, height: 800 });

    await phoneA.getByRole("button", { name: "This is my first device" }).click();
    await expect(phoneA.getByRole("heading", { name: "Start fresh on this computer" })).toBeVisible();
    await expect(phoneA.getByPlaceholder("Code you were given")).toBeVisible();
    await shot(phoneA, "sync-access-desktop-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-access-desktop-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 390, height: 844 });
    // The window is narrow now. It is still a computer, and the words say so.
    await expect(phoneA.getByRole("heading", { name: "Start fresh on this computer" })).toBeVisible();
    await shot(phoneA, "sync-access-phone-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-access-phone-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 1280, height: 800 });

    await phoneA.locator("[data-access-code]").fill(access);
    await phoneA.getByRole("button", { name: "Continue" }).click();
    await expect(phoneA.locator(".sync-word")).toHaveCount(12);
    await expect(phoneA.getByText("Or scan this to recover")).toHaveCount(0);
    await expect(phoneA.getByText("This picture is as secret as the words.")).toHaveCount(0);
    await expect(phoneA.locator(".sync-panel svg")).toHaveCount(0);
    await expect(phoneA.getByRole("checkbox", { name: "I wrote these down" })).toBeVisible();
    await expect(phoneA.getByRole("button", { name: "Print" })).toBeVisible();
    await expect(phoneA.getByRole("button", { name: "Copy" })).toBeVisible();
    await expectWordsFill(phoneA);
    await expectQuietChip(phoneA);
    const words = await phoneA.locator(".sync-word").evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-word")));
    await shot(phoneA, "sync-words-desktop-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-words-desktop-dark");
    await theme(phoneA, "light");

    await phoneA.setViewportSize({ width: 390, height: 844 });
    await expect(phoneA.getByRole("heading", { name: "Save your recovery words" })).toBeVisible();
    await expect(phoneA.locator(".sync-panel svg")).toHaveCount(0);
    await expectWordsFill(phoneA);
    await expectQuietChip(phoneA);
    await shot(phoneA, "sync-words-phone-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-words-phone-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 1280, height: 800 });
    await expect(phoneA.getByRole("heading", { name: "Save your recovery words" })).toBeVisible();

    await phoneA.getByRole("checkbox", { name: "I wrote these down" }).check();
    await phoneA.getByRole("button", { name: "I saved them" }).click();
    for (let step = 0; step < 3; step += 1) {
      const legend = phoneA.locator(".sync-ask").nth(step).locator("legend");
      const n = Number((await legend.innerText()).replace(/\D/g, ""));
      const choices = phoneA.locator(".sync-ask").nth(step).getByRole("button");
      const wordsOnly = await choices.evaluateAll((nodes) => (
        nodes.length === 6
        && nodes.every((node) => /^[a-z]+$/.test(node.textContent || "") && !(node.textContent || "").includes("<"))
      ));
      expect(wordsOnly).toBe(true);
      await phoneA.locator(".sync-ask").nth(step).getByRole("button", { name: words[n - 1], exact: true }).click();
    }
    await phoneA.getByRole("button", { name: "These match" }).click();
    await includeExistingPages(phoneA);
    // Checking the words derives a key, then saves. WebKit can take longer
    // than the default wait, and a stuck screen should name itself.
    await expect.poll(async () => {
      if (await phoneA.getByRole("heading", { name: "✓ Sync is on" }).count()) return "ready";
      const err = phoneA.locator(".sync-panel .sync-err, .sync-panel [role='alert']");
      if (await err.count()) {
        const text = (await err.first().innerText()).trim();
        if (text) return `error: ${text}`;
      }
      const heading = phoneA.locator(".sync-panel h2");
      if (!(await heading.count())) return "no heading";
      return `waiting: ${(await heading.first().innerText()).trim()}`;
    }, { timeout: 60_000 }).toBe("ready");
    await expect(phoneA.locator("[data-exchange]")).toHaveText(/\d+:\d+/);
    await expect(phoneA.locator("[data-page-scope]")).toContainText("Other devices may still be catching up");
    await shot(phoneA, "sync-ready-desktop-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-ready-desktop-dark");
    await theme(phoneA, "light");

    await phoneA.setViewportSize({ width: 390, height: 844 });
    await expect(phoneA.getByRole("heading", { name: "✓ Sync is on" })).toBeVisible();
    await shot(phoneA, "sync-ready-phone-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-ready-phone-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 1280, height: 800 });

    await phoneA.getByRole("button", { name: "Done" }).click();
    await expect(phoneA.getByRole("heading", { name: "Sync is on", exact: true })).toBeVisible();
    await expectHomeGaps(phoneA);
    await phoneA.setViewportSize({ width: 390, height: 844 });
    await expect(phoneA.getByRole("heading", { name: "Sync is on", exact: true })).toBeVisible();
    await expectHomeGaps(phoneA);
    await phoneA.setViewportSize({ width: 1280, height: 800 });

    await phoneA.getByRole("button", { name: "Add a phone or computer" }).click();
    const code = (await phoneA.locator(".sync-invite-code").innerText()).trim();
    await expect(phoneA.getByText("Or scan this picture")).toBeVisible();
    await expect(phoneA.locator(".sync-qr svg")).toBeVisible();
    await shot(phoneA, "sync-invite-desktop-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-invite-desktop-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 390, height: 844 });
    await expect(phoneA.getByRole("heading", { name: "Add a phone or computer" })).toBeVisible();
    await shot(phoneA, "sync-invite-phone-light");
    await theme(phoneA, "dark");
    await shot(phoneA, "sync-invite-phone-dark");
    await theme(phoneA, "light");
    await phoneA.setViewportSize({ width: 1280, height: 800 });

    const harbor = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    contexts.push(harbor);
    await harbor.route("**/v1/**", handle);
    const phoneB = await harbor.newPage();
    await phoneB.goto("/app/", { waitUntil: "domcontentloaded" });
    await phoneB.waitForSelector("[data-loading]", { state: "detached" });
    await syncReady(phoneB);
    await phoneB.getByRole("button", { name: "Settings" }).click();
    await phoneB.locator("[data-settings-tab='sync']").click();
    await phoneB.getByRole("button", { name: "My pages already sync on another device" }).click();
    await expectJoinLayout(phoneB);
    await shot(phoneB, "sync-join-desktop-light");
    await theme(phoneB, "dark");
    await shot(phoneB, "sync-join-desktop-dark");
    await theme(phoneB, "light");
    await phoneB.setViewportSize({ width: 390, height: 844 });
    await expect(phoneB.getByRole("heading", { name: "Join your synced pages" })).toBeVisible();
    await expectJoinLayout(phoneB);
    await shot(phoneB, "sync-join-phone-light");
    await theme(phoneB, "dark");
    await shot(phoneB, "sync-join-phone-dark");
    await theme(phoneB, "light");
    await phoneB.setViewportSize({ width: 1280, height: 800 });

    await phoneB.getByRole("textbox", { name: "Name this phone or computer" }).fill("Harbor phone");
    await phoneB.locator("[data-join-code]").fill(code);
    await phoneB.getByRole("button", { name: "Join", exact: true }).click();
    await expect(phoneA.getByRole("heading", { name: "Is this Harbor phone?" })).toBeVisible({ timeout: 5000 });
    await phoneA.getByRole("button", { name: "Yes, approve it" }).click();
    await expect(phoneB.getByRole("heading", { name: "Do these match?" })).toBeVisible({ timeout: 30000 });
    await expect(phoneA.getByRole("heading", { name: "Compare with Harbor phone" })).toBeVisible();
    for (const selector of [".sync-code", ".sync-words"]) {
      const first = await phoneA.locator(selector).textContent();
      const second = await phoneB.locator(selector).textContent();
      expect(Boolean(first) && first === second).toBe(true);
    }
    await phoneB.getByRole("button", { name: "These match" }).click();
    await expect(phoneB.getByRole("heading", { name: "Pages already on this computer" })).toBeVisible();
    await expect(phoneB.getByRole("button", { name: "Bring these pages into sync" })).toBeVisible();
    await expect(phoneB.getByText(/out of sync on the other device/)).toBeVisible();
    await phoneB.getByRole("button", { name: "Leave them on this computer" }).click();
    await expect(phoneB.getByRole("heading", { name: "Sync is on", exact: true })).toBeVisible({ timeout: 30000 });
    await phoneA.getByRole("group", { name: "Harbor phone", exact: true }).getByRole("button", { name: "Remove" }).click();
    await expect(phoneA.getByRole("heading", { name: "Remove Harbor phone?" })).toBeVisible();
    await phoneA.getByRole("button", { name: "Remove", exact: true }).click();
    await expect(phoneA.locator(".sync-device")).toHaveCount(1);
    await phoneB.locator("[data-sync-now]").click();
    await expect(phoneB.getByRole("heading", { name: "Last known devices" })).toBeVisible();
    await expect(phoneB.locator("[data-sync-error]")).toContainText("still linked");
    await expect(phoneB.locator("[data-device-action=remove]")).toBeDisabled();
    await expect(phoneB.locator("[data-sync-add]")).toBeDisabled();
    await expect(phoneB.getByRole("button", { name: "Turn sync off" })).toBeEnabled();
  } finally {
    for (const context of contexts) await context.close().catch(() => {});
    box.child.kill();
  }
});
