import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { LIVE, startBox, mint, startDriver, secretFile } from "./joined-driver.mjs";
import { includeExistingPages } from "./sync-setup.mjs";

test.skip(!process.env.OMACUS_JOINED || !!LIVE, "needs a desktop binary and the loopback Worker");
test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

test("a phone and a restarted desktop exchange edits across an offline PWA reload", async ({ page, context, browserName }) => {
  test.setTimeout(180000);
  const root = mkdtempSync(join(tmpdir(), "omacus-phone-"));
  const down = process.env.OMACUS_SW_DOWN || "/tmp/omacus-e2e-down";
  const box = startBox();
  const profile = join(root, "desk");
  const env = {
    OMACUS_E2E_PASS_FILE: join(root, "password"),
    OMACUS_E2E_ACCESS_FILE: join(root, "access"),
    OMACUS_E2E_INVITE_FILE: join(root, "invite"),
  };
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const editor = page.locator(".cm-content");
  let desk;
  try {
    await box.ready;
    secretFile(env.OMACUS_E2E_PASS_FILE, randomBytes(18).toString("hex"));
    secretFile(env.OMACUS_E2E_ACCESS_FILE, await mint());
    desk = startDriver(profile, env);
    await desk.send("setup");
    await desk.send("invite");
    await page.goto("/app/?sw=1&sync=1", { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => !!navigator.serviceWorker?.controller);
    await page.getByRole("button", { name: "Set up sync" }).tap();
    await page.getByRole("button", { name: "My pages already sync on another device" }).tap();
    await page.locator("[data-join-code]").fill(readFileSync(env.OMACUS_E2E_INVITE_FILE, "utf8").trim());
    await page.getByRole("button", { name: "Join", exact: true }).tap();
    await expect(page.getByRole("heading", { name: "Approve on your other device" })).toBeVisible();
    await desk.send("approve");
    await page.getByRole("button", { name: "These match" }).tap();
    await includeExistingPages(page);
    await expect(page.locator("[data-sync-linked]")).toBeVisible();
    await page.locator(".settings-head [data-action='close-settings']").tap();
    await page.locator(".sheets-toggle").tap();
    await page.locator(".side-row[data-id=oats]").tap();
    await expect(editor).toContainText("bowl 2");

    const replace = async (text) => {
      const insert = await editor.evaluate(async (node, text) => {
        const { EditorView } = await import("./editor.js");
        const { changedSpan } = await import("./library-state.mjs");
        const view = EditorView.findFromDOM(node);
        const change = changedSpan(view.state.doc.toString(), text);
        view.focus();
        view.dispatch({ selection: { anchor: change.from, head: change.to } });
        return change.insert;
      }, text);
      await expect(editor).toBeFocused();
      await page.keyboard.insertText(insert);
      await expect.poll(() => editor.evaluate(async (node) => {
        const { EditorView } = await import("./editor.js");
        return EditorView.findFromDOM(node).state.doc.toString();
      })).toBe(text);
    };
    const desktopText = async () => {
      await desk.send("sync");
      return (await desk.send("text oats")).detail.text;
    };
    await replace("# Oats\nbowl 2\nmilk 4");
    await expect.poll(desktopText).toBe("# Oats\nbowl 2\nmilk 4");
    const closed = once(desk.child, "exit");
    await desk.send("quit");
    await closed;
    desk = startDriver(profile, env);
    await desk.send("unlock");
    expect((await desk.send("text oats")).detail.text).toBe("# Oats\nbowl 2\nmilk 4");

    const setOffline = async (offline) => {
      if (browserName === "chromium") await context.setOffline(offline);
      else if (offline) writeFileSync(down, "1");
      else rmSync(down, { force: true });
    };
    await setOffline(true);
    await replace("# Oats\nbowl 2\nmilk 4\nhoney 5");
    await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
    await page.evaluate(async () => (await import("./store.js")).drained());
    await page.reload({ waitUntil: "domcontentloaded" });
    await expect(editor).toContainText("honey 5");
    await expect(page.locator(".sync-chip")).toHaveAttribute("data-state", "offline");
    const update = join(root, "updated.txt");
    writeFileSync(update, "# Oats\nbowl 2\nmilk 4\nfruit 6");
    await desk.send(`rename oats ${update}`);
    await setOffline(false);
    await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
    await expect(editor).toContainText("fruit 6");
    await expect(editor).toContainText("honey 5");
    await expect.poll(desktopText).toContain("honey 5");
    const both = await desktopText();
    for (const entry of ["bowl 2", "milk 4", "fruit 6", "honey 5"]) {
      expect(both.split("\n").filter((line) => line === entry)).toHaveLength(1);
    }
    await page.reload({ waitUntil: "domcontentloaded" });
    await expect(page.locator(".sync-chip")).toHaveAttribute("data-ready", "1");
    await expect(editor).toContainText("honey 5");
    await expect(editor).toContainText("fruit 6");
    await setOffline(true);
    await replace(both.replace("bowl 2", "bowl 7"));
    await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
    await page.evaluate(async () => (await import("./store.js")).drained());
    const theirs = both.replace("bowl 2", "bowl 9");
    writeFileSync(update, theirs);
    await desk.send(`rename oats ${update}`);
    await setOffline(false);
    await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
    await expect(page.locator("[data-pick-ours]")).toHaveText("bowl 7");
    await expect(page.locator("[data-pick-theirs]")).toHaveText("bowl 9");
    await page.locator("[data-pick-other]").tap();
    await expect(editor).toContainText("bowl 9");
    await expect.poll(desktopText).toBe(theirs);
    await page.reload({ waitUntil: "domcontentloaded" });
    await expect(editor).toContainText("bowl 9");
    await expect(page.locator("[data-pick]")).toBeHidden();
    expect(errors).toEqual([]);
  } finally {
    if (browserName === "webkit") rmSync(down, { force: true });
    desk?.child.kill();
    box.child.kill();
    rmSync(root, { recursive: true, force: true });
  }
});
