import { chromium, webkit, expect } from "@playwright/test";
import { writeFileSync } from "node:fs";
import assert from "node:assert/strict";

const browsers = { chromium, webkit };
const url = "http://127.0.0.1:" + (process.env.OMACUS_PREVIEW_PORT ?? 4173) + "/app/";
const n = +(process.env.SAMPLES || 20);
const phone = { isMobile: true, hasTouch: true, viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 };
const book = ["Supplies", "Catering", "Studio", "Venue", "Transport", "Lodging", "Garden", "Kitchen"];
const results = [];
const out = process.argv[2];
const fmt = x => +x.toFixed(2);

function fixture(size, refs) {
  const lines = ["# Trip Budget", "fare = 12 + 34", "fare * 2", "Hotel: 4 * $150", "16% tip on $84", "3.5 km in miles",
    refs ? "@supplies.cost + fare" : "Lunch: $32 split 4 ways", "", "# Expenses", "// Tickets and meals"];
  for (let i = 0; lines.length < size - 1; i++) {
    const day = Math.floor(i / 8) + 1;
    lines.push([`# Day ${day}`, `Tickets: ${i % 5 + 1} * ${10 + i % 53}`, `Coffee: $${3 + i % 9}`,
      `Lunch: $${28 + i % 7} + $6`, `Transport: ${2 + i % 8} * fare`, `total`, `prev / 2`, ""][i % 8]);
  }
  lines.push("Return: 14 + 8");
  const text = lines.join("\n");
  const order = ["trip", ...book.map(x => x.toLowerCase())];
  const data = {
    index: JSON.stringify({ order, active: "trip", seeded: true, handles: Object.fromEntries(order.map(id => [id, id])) }),
    "page:trip": text,
    rates: JSON.stringify({ at: Date.now(), rates: { USD: 1, EUR: 0.92, JPY: 150 } })
  };
  for (let i = 0; i < book.length; i++) {
    data["page:" + order[i + 1]] = `# ${book[i]}\ncost = ${10 + i}\ncost * 3\n$24 + $56\n14 km in miles\nsubtotal = cost * 6\nsubtotal / 2\nsubtotal + cost\n`;
  }
  return { text, storageState: { origins: [{ origin: new URL(url).origin,
    localStorage: Object.entries(data).map(([k, value]) => ({ name: "omacus:" + k, value })) }], cookies: [] } };
}

function observe() {
  window.measured = { start: 0, pair: ["46", "92"], sheetDone: 0 };
  const nextFrame = () => {
    const m = window.measured;
    if (m.answer != null) return;
    const editor = document.querySelector(".cm-content");
    if (m.editor == null && !document.querySelector("[data-loading]") && editor?.isContentEditable &&
        document.querySelector("[data-title]")?.textContent === "Trip Budget" && editor.getBoundingClientRect().height > 0) {
      m.editor = performance.now() - m.start;
    }
    if (m.editor != null) {
      const nodes = editor.querySelectorAll(".res:not(.stale)");
      const linked = editor.querySelectorAll(".cm-line")[6]?.textContent.includes("@supplies.");
      const linkReady = !linked || nodes[5]?.textContent === (m.pair[0] === "46" ? "56" : "25");
      if (linkReady && m.pair.every((value, i) => {
        const rect = nodes[i]?.getBoundingClientRect();
        return rect?.width && rect.top > 0 && rect.bottom < visualViewport.height && nodes[i].textContent === value;
      })) {
        m.answer = performance.now() - m.start;
        return;
      }
    }
    requestAnimationFrame(nextFrame);
  };
  window.Worker = class extends Worker {
    constructor(...args) {
      super(...args);
      this.addEventListener("message", ({ data }) => {
        const m = window.measured;
        if (data.type === "ready") m.workerReady = performance.now();
        if (data.type !== "sheet") return;
        m.reply ??= performance.now() - m.start;
        if (data.done) m.sheetDone = performance.now() - m.start;
      });
    }
    postMessage(data, ...other) {
      const m = window.measured;
      if (data.type === "sheet") {
        m.sent ??= performance.now() - m.start;
        m.posts = (m.posts || 0) + 1;
      }
      super.postMessage(data, ...other);
    }
  };
  requestAnimationFrame(nextFrame);
  addEventListener("keydown", event => {
    if (!event.target.closest(".cm-content")) return;
    const short = event.key === "Backspace";
    window.measured = { start: performance.now(), editor: 0, pair: short ? ["15", "30"] : ["46", "92"] };
    requestAnimationFrame(nextFrame);
  }, true);
}

async function sample(page, expected) {
  await page.waitForFunction(() => window.measured?.answer && window.measured?.sheetDone, null, { timeout: 20000 });
  return page.evaluate(async expected => {
    const { EditorView } = await import("./editor.js");
    const doc = EditorView.findFromDOM(document.querySelector(".cm-content")).state.doc;
    return {
      ...window.measured,
      controlled: !!navigator.serviceWorker.controller,
      lines: doc.lines,
      intact: expected === doc.toString(),
    };
  }, expected);
}

function summarize(rows) {
  const stats = {};
  for (const key of ["cold", "warm", "backspace", "insert"]) {
    const ms = rows.map(r => r[key]);
    const metric = (k) => {
      const sorted = ms.map(m => m[k]).sort((a, b) => a - b);
      const mid = Math.floor(ms.length / 2);
      return [fmt((sorted[mid] + sorted[ms.length - mid - 1]) / 2), fmt(sorted[Math.ceil(ms.length * 0.9) - 1])];
    };
    stats[key] = { editor: metric("editor"), answer: metric("answer"), sent: metric("sent"), reply: metric("reply"), done: metric("sheetDone"),
      intact: ms.filter(m => m.intact).length, n: ms.length };
  }
  return stats;
}

for (const browserName of (process.env.BROWSERS || "chromium webkit").split(" ")) {
  const browser = await browsers[browserName].launch();
  try {
    for (const scenario of (process.env.SCENARIOS || "normal long linked").split(" ")) {
      const size = scenario === "long" ? 500 : 24;
      const { text, storageState } = fixture(size, scenario === "linked");
      const seed = await browser.newContext({ ...phone, storageState });
      const prep = await seed.newPage();
      await prep.goto(url);
      await prep.waitForFunction(() => document.querySelector(".res")?.textContent === "46");
      await prep.evaluate(async () => (await import("./store.js")).drained());
      const populated = await seed.storageState({ indexedDB: true });
      assert(populated.origins[0].indexedDB.some(db => db.name === "omacus"));
      await seed.close();
      const rows = [];
      for (let i = 0; i < n; i++) {
        const ctx = await browser.newContext({ ...phone, storageState: populated });
        const p = await ctx.newPage();
        p.on("pageerror", err => console.error(err));
        await p.addInitScript(observe);
        await p.goto(url + "?sw=1", { waitUntil: "domcontentloaded" });
        const cold = await sample(p, text);
        await p.waitForFunction(() => navigator.serviceWorker.controller);
        await expect.poll(() => p.evaluate(() => {
          const sw = navigator.serviceWorker.controller;
          return new Promise(resolve => {
            const channel = new MessageChannel();
            const timer = setTimeout(() => resolve(false), 1000);
            channel.port1.onmessage = event => {
              clearTimeout(timer);
              resolve(event.data.ready);
            };
            sw.postMessage({ type: "shell-status" }, [channel.port2]);
          });
        })).toBe(true);
        await p.reload({ waitUntil: "domcontentloaded" });
        const warm = await sample(p, text);
        assert(cold.intact && warm.intact && warm.controlled);
        await p.evaluate(async () => {
          const { EditorView } = await import("./editor.js");
          const v = EditorView.findFromDOM(document.querySelector(".cm-content"));
          v.focus();
          v.dispatch({ selection: { anchor: v.state.doc.line(2).to } });
          Object.defineProperty(visualViewport, "height", { value: innerHeight - 344 });
          visualViewport.dispatchEvent(new Event("resize"));
        });
        await p.waitForTimeout(80 + (i * 7) % 17);
        await p.keyboard.press("Backspace");
        const backspace = await sample(p, text.replace("12 + 34", "12 + 3"));
        await p.waitForTimeout(80 + (i * 5) % 17);
        await p.keyboard.press("4");
        const insert = await sample(p, text);
        await ctx.close();
        const row = { browserName, version: browser.version(), scenario, i, cold, warm, backspace, insert };
        rows.push(row);
        results.push(row);
      }
      console.log(browserName, browser.version(), scenario, JSON.stringify(summarize(rows)));
      if (out) writeFileSync(out, JSON.stringify(results, null, 2));
    }
  } finally { await browser.close(); }
}
