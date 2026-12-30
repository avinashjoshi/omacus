import { spawn } from "node:child_process";
import { once } from "node:events";
import { expect, test } from "@playwright/test";
import { SYNC_URL } from "../../site/app/sync-config.js";
import { LIVE, mint, startBox } from "./joined-driver.mjs";
import { shellStatus } from "./shell-status.mjs";
import { includeExistingPages } from "./sync-setup.mjs";

test.skip(process.env.OMACUS_JOINED !== "1" || !!LIVE || !!SYNC_URL,
  "Local only: OMACUS_JOINED=1 npx playwright test tests/e2e/joined-reconnect.spec.mjs --retries=0");

const phoneUrl = new URL("http://127.0.0.1:4194/app/?sw=1");
const plan = "# Plan\n// north maple\n// river\n// south lily\n// shore\n// west pine\n@source.cost * 3\n// note:";
const basis = "# Basis\ncost = 10";
const handles = { plan: "plan", basis: "source" };
const offline = plan.replace("lily", "daisy");
const peer = plan.replace("maple", "hazel");
const merged = "# Plan\n// north hazel\n// river\n// south daisy\n// shore\n// west pine\n@source.cost * 3\n// note:";
const incoming = merged.replace("pine", "evergreen");
const prefix = " local typing";
const rest = " continues through the incoming change!";
const finished = incoming + prefix + rest;
const updated = "# Basis\ncost = 15";

const click = (page, name) => page.getByRole("button", { name }).click();
const published = page => page.waitForResponse(response =>
  response.request().method() === "PUT" && response.status() === 200 &&
  /\/v1\/mailboxes\/[a-f0-9]{64}$/.test(response.url()), { timeout: 20000 });

async function pair(desk, phone) {
  await desk.addInitScript(({ plan, basis, handles }) => {
    if (!location.search.includes("sync=1")) return;
    localStorage.setItem("omacus:index", JSON.stringify({ active: "plan", order: ["plan", "basis"], handles, seeded: true }));
    localStorage.setItem("omacus:page:plan", plan);
    localStorage.setItem("omacus:page:basis", basis);
  }, { plan, basis, handles });
  await desk.goto("/app/?sync=1");
  await click(desk, "Set up sync");
  await click(desk, "This is my first device");
  await desk.locator("[data-access-code]").fill(await mint());
  await click(desk, "Continue");
  await expect(desk.locator(".sync-word")).toHaveCount(12);
  const words = await desk.locator(".sync-word").evaluateAll(nodes => nodes.map(node => node.dataset.word));
  await desk.getByRole("checkbox", { name: "I wrote these down" }).check();
  await click(desk, "I saved them");
  for (let i = 0; i < 3; i++) {
    const ask = desk.locator(".sync-ask").nth(i);
    const n = Number((await ask.locator("legend").innerText()).replace(/\D/g, ""));
    await ask.getByRole("button", { name: words[n - 1], exact: true }).click();
  }
  await click(desk, "These match");
  await includeExistingPages(desk);
  await click(desk, "Done");
  await Promise.all([published(desk), click(desk, "Sync now")]);
  await expect(desk.locator(".sync-chip")).toHaveAttribute("data-state", "on");

  await phone.addInitScript(() => {
    if (location.search.includes("sync=setup")) {
      document.addEventListener("readystatechange", () => { document.documentElement.dataset.syncBlank = "1"; }, { once: true });
    }
  });
  await phone.goto(phoneUrl + "&sync=setup");
  await click(phone, "My pages already sync on another device");
  await click(phone, "Use recovery words");
  await phone.locator("[data-recover-name]").fill("Orchard");
  await phone.locator(".sync-phrase").fill(words.join(" "));
  await Promise.all([published(phone), click(phone, "Open my pages")]);
  await expect(phone.locator("[data-sync-linked]")).toBeVisible();
  await expect(desk.locator(".sync-device")).toHaveCount(2);
  for (const page of [desk, phone]) await page.locator(".settings-head [data-action='close-settings']").click();
}

async function edit(page, before, after) {
  const insert = await page.locator(".cm-content").evaluate(async (node, [before, after]) => {
    const { EditorView } = await import("./editor.js");
    const { changedSpan } = await import("./library-state.mjs");
    const view = EditorView.findFromDOM(node);
    if (view.state.doc.toString() !== before) throw new Error("unexpected page before edit");
    const change = changedSpan(before, after);
    view.focus();
    view.dispatch({ selection: { anchor: change.from, head: change.to } });
    return change.insert;
  }, [before, after]);
  await page.keyboard.insertText(insert);
}

async function editor(page, text, active = "plan", caret = false) {
  const expected = { active, text };
  if (caret) expected.selection = [text.length, text.length];
  await expect.poll(() => page.locator(".cm-content").evaluate(async node => {
    const { EditorView } = await import("./editor.js");
    const { doc, selection } = EditorView.findFromDOM(node).state;
    return {
      active: document.querySelector(".side-row[aria-current=true]")?.dataset.id,
      text: doc.toString(),
      selection: [selection.main.anchor, selection.main.head],
    };
  })).toMatchObject(expected);
}

async function saved(page, text, source = basis, active = "plan") {
  const pages = [text, source];
  await editor(page, active === "plan" ? text : source, active);
  await expect.poll(() => page.evaluate(async () => {
    const { docSnapshot, docConflicts } = await import("./pkg/omacus_web.js");
    const get = request => new Promise((resolve, reject) => {
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    const db = await get(indexedDB.open("omacus"));
    const kv = db.transaction("kv").objectStore("kv");
    const keys = ["index", "library-doc", "page:plan", "page:basis"];
    const reads = keys.map(key => get(kv.get(key)));
    db.close();
    const [index, raw, ...pages] = await Promise.all(reads);
    if (!index || !raw) return null;
    const { active, order, handles } = JSON.parse(index);
    const doc = Uint8Array.from(atob(raw), c => c.charCodeAt(0));
    return { active, order, handles, pages, snapshots: order.map(id => docSnapshot(doc, id)),
      conflicts: JSON.parse(docConflicts(doc) || "[]").length };
  })).toEqual({ active, order: ["plan", "basis"], handles, pages, snapshots: pages, conflicts: 0 });
  await expect(page.locator("[data-pick]")).toBeHidden();
}

async function answer(page, text, value) {
  await expect(page.locator(".cm-line .res:not(.stale)")).toHaveText([value]);
  await page.evaluate(() => { window.copied = null; });
  await page.locator("[data-menu-button]").click();
  await page.locator('[data-menu-open="copy"]').click();
  await page.locator('[data-menu] [data-action="copy"]').click();
  await expect.poll(() => page.evaluate(() => window.copied)).toBe(text.replace("@source.cost * 3", `$&    ${value}`));
}

async function holdDelivery(phone) {
  await phone.evaluate(() => {
    const original = window.fetch;
    window.fetch = async (...args) => {
      const response = await original(...args);
      if (args[1]?.method === "GET" && response.status === 200 && /\/v1\/mailboxes\/[a-f0-9]{64}$/.test(response.url)) {
        window.fetch = original;
        window.held = response.headers.get("ETag");
        await new Promise(resolve => { window.release = resolve; });
      }
      return response;
    };
  });
}

test("a peer edit lands between keystrokes after an offline reload", async ({ page: desk, browser, browserName }) => {
  test.setTimeout(180000);
  const mobile = await browser.newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  const errors = [];
  for (const context of [desk.context(), mobile]) {
    context.on("weberror", error => errors.push(error.error().message));
    await context.route(url => url.hostname !== "127.0.0.1", route => route.abort());
    await context.addInitScript(() => {
      if (location.hostname !== "127.0.0.1") return;
      localStorage.setItem("omacus:rates", JSON.stringify({ rates: { USD: 1 }, at: Date.now() }));
      Object.defineProperty(navigator, "clipboard", { value: { writeText: async text => { window.copied = text; } } });
    });
  }
  const phone = await mobile.newPage();
  const box = startBox();
  let server;
  async function online() {
    await expect(fetch(phoneUrl), "phone origin must be unused").rejects.toThrow();
    server = spawn(process.execPath, ["tests/e2e/server.mjs"], {
      env: { ...process.env, OMACUS_PREVIEW_PORT: phoneUrl.port, OMACUS_PREVIEW_HOST: phoneUrl.hostname },
      stdio: "inherit",
    });
    await expect.poll(() => fetch(phoneUrl).then(r => r.ok, () => false)).toBe(true);
    if (browserName === "chromium") await mobile.setOffline(false);
  }
  async function disconnect() {
    expect(server.exitCode).toBeNull();
    const stopped = once(server, "exit");
    server.kill();
    await stopped;
    if (browserName === "chromium") await mobile.setOffline(true);
    await expect(fetch(phoneUrl)).rejects.toThrow();
  }
  try {
    await test.step("link two profiles and copy 30", async () => {
      await box.ready;
      await online();
      await pair(desk, phone);
      await expect.poll(() => phone.evaluate(shellStatus)).toBe("ready");
      await saved(desk, plan);
      await saved(phone, plan);
      await answer(phone, plan, "30");
    });
    await test.step("edit separately and reload the offline phone", async () => {
      await disconnect();
      await edit(phone, plan, offline);
      await saved(phone, offline);
      await Promise.all([published(desk), edit(desk, plan, peer)]);
      await saved(desk, peer);
      await phone.reload({ waitUntil: "domcontentloaded" });
      await expect(phone.locator(".sync-chip")).toHaveAttribute("data-state", "offline");
      await saved(phone, offline);
      await answer(phone, offline, "30");
    });
    await test.step("reconnect and merge both edits", async () => {
      await online();
      await phone.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
      await saved(phone, merged);
      await saved(desk, merged);
    });
    await test.step("hold the peer revision until the prefix is in CodeMirror", async () => {
      await holdDelivery(phone);
      const [write] = await Promise.all([published(desk), edit(desk, merged, incoming)]);
      const { revision } = await write.json();
      await expect.poll(() => phone.evaluate(() => window.held)).toBe(`"${revision}"`);
      await phone.locator(".cm-content").focus();
      await phone.keyboard.press("ControlOrMeta+a");
      await phone.keyboard.press("ArrowRight");
      await phone.keyboard.type(prefix);
      await editor(phone, merged + prefix, "plan", true);
    });
    await test.step("release, check the shifted caret, then finish typing", async () => {
      await phone.evaluate(() => window.release());
      await editor(phone, incoming + prefix, "plan", true);
      await phone.keyboard.type(rest);
      await saved(phone, finished);
      await saved(desk, finished);
      await editor(phone, finished, "plan", true);
      await answer(phone, finished, "30");
    });
    await test.step("change the linked source and copy 45 without switching pages", async () => {
      await desk.locator('.side-row[data-id="basis"] .side-name').click();
      await edit(desk, basis, updated);
      await saved(desk, finished, updated, "basis");
      await saved(phone, finished, updated);
      await answer(phone, finished, "45");
      await editor(phone, finished, "plan", true);
    });
    await test.step("open the same page and copy 45 in a fresh offline tab", async () => {
      await disconnect();
      await phone.close();
      const reopened = await mobile.newPage();
      await reopened.goto(phoneUrl.href, { waitUntil: "domcontentloaded" });
      await expect.poll(() => reopened.evaluate(shellStatus)).toBe("ready");
      await saved(reopened, finished, updated);
      await answer(reopened, finished, "45");
      expect(errors).toEqual([]);
    });
  } finally {
    server?.kill();
    box.child.kill();
    await mobile.close();
  }
});
