import { expect, test } from "@playwright/test";

test.use({ serviceWorkers: "block" });

const trip = "# Trip budget\nfare = 1";
const harbor = "# Harbor\nbread = 4";

async function open(page) {
  await page.goto("/app/");
  await page.locator("[data-loading]").waitFor({ state: "detached" });
  await page.evaluate(async () => (await import("./store.js")).drained());
}

test.beforeEach(async ({ page, context }) => {
  await context.route("https://**", route => route.abort());
  await page.addInitScript(([trip, harbor]) => {
    if (sessionStorage.seeded) return;
    sessionStorage.seeded = "1";
    const order = ["trip", "harbor"];
    localStorage.setItem("omacus:index", JSON.stringify({
      active: "trip", order, seeded: true, handles: { trip: "trip", harbor: "harbor" },
      tree: order.map(id => ({ type: "page", id })),
    }));
    localStorage.setItem("omacus:page:trip", trip);
    localStorage.setItem("omacus:page:harbor", harbor);
  }, [trip, harbor]);
  await open(page);
});

async function draft(page) {
  await page.clock.install({ time: new Date("2025-01-01T10:00:00Z") });
  await page.clock.pauseAt(new Date("2025-01-01T11:00:00Z"));
  await page.evaluate(async () => {
    const { EditorView } = await import("./editor.js");
    const view = EditorView.findFromDOM(document.querySelector(".cm-content"));
    view.focus();
    view.dispatch({ selection: { anchor: view.state.doc.length } });
  });
  await page.keyboard.press("7");
  await page.locator("[data-side-search]").focus();
}

async function saved(page) {
  return page.evaluate(async () => {
    const { EditorView } = await import("./editor.js");
    const { docSnapshot } = await import("./pkg/omacus_web.js");
    await (await import("./store.js")).drained();
    const read = request => new Promise((resolve, reject) => {
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
    const db = await read(indexedDB.open("omacus"));
    const kv = db.transaction("kv").objectStore("kv");
    const [text, doc] = await Promise.all([read(kv.get("page:trip")), read(kv.get("library-doc"))]);
    db.close();
    return {
      text: text ?? null,
      snapshot: docSnapshot(Uint8Array.from(atob(doc), c => c.charCodeAt(0)), "trip"),
      editor: EditorView.findFromDOM(document.querySelector(".cm-content")).state.doc.toString(),
    };
  });
}

async function reopen(page, text = trip + "7") {
  await open(page);
  await page.locator('[data-id="trip"]').click();
  expect(await saved(page)).toEqual({ text, snapshot: text, editor: text });
}

test("a blurred draft survives another tab selecting a different page", async ({ page, context }) => {
  const other = await context.newPage();
  await open(other);
  await draft(page);
  await other.locator('[data-id="harbor"]').click();
  await expect.poll(() => page.evaluate(async () => JSON.parse((await import("./store.js")).get("index")).active)).toBe("harbor");
  await page.clock.runFor(301);
  expect(await saved(page)).toEqual({ text: trip + "7", snapshot: trip + "7", editor: trip + "7" });
  await other.close();
  await reopen(page);
});

test("importing a page before autosave keeps the edit on the original page", async ({ page }) => {
  await draft(page);
  const lunch = "# Lunch\ntea = 3";
  await page.locator("[data-import]").setInputFiles({ name: "lunch.txt", mimeType: "text/plain", buffer: Buffer.from(lunch) });
  await expect(page.locator("[data-title]")).toHaveText("Lunch");
  await page.clock.runFor(301);
  expect(await saved(page)).toEqual({ text: trip + "7", snapshot: trip + "7", editor: lunch });
  await reopen(page);
});

async function concurrentEdit(page, line, insert) {
  const other = await page.context().newPage();
  await open(other);
  await draft(page);
  await other.evaluate(async ({ line, insert }) => {
    const { EditorView } = await import("./editor.js");
    const view = EditorView.findFromDOM(document.querySelector(".cm-content"));
    const { from, to } = view.state.doc.line(line);
    view.dispatch({ changes: { from, to, insert } });
    document.querySelector('[data-id="harbor"]').click();
    await (await import("./store.js")).drained();
  }, { line, insert });
  const storedDoc = tab => tab.evaluate(async () => (await import("./store.js")).get("library-doc"));
  await expect.poll(() => storedDoc(page)).toBe(await storedDoc(other));
  await other.close();
  await page.clock.runFor(301);
}

test("independent edits to the same page are merged before saving the draft", async ({ page }) => {
  await concurrentEdit(page, 1, "# Travel");
  const merged = "# Travel\nfare = 17";
  expect(await saved(page)).toEqual({ text: merged, snapshot: merged, editor: merged });
  await reopen(page, merged);
});

test("competing edits to the same line still ask which line to keep", async ({ page }) => {
  await concurrentEdit(page, 2, "fare = 6");
  await expect(page.locator("[data-pick-ours]")).toHaveText("fare = 17");
  await expect(page.locator("[data-pick-theirs]")).toHaveText("fare = 6");
  await page.locator("[data-pick-other]").click();
  await expect(page.locator("[data-pick]")).toBeHidden();
  await reopen(page, "# Trip budget\nfare = 6");
});

test("another tab deleting the draft does not write it back on leaving the page", async ({ page, context }) => {
  const other = await context.newPage();
  await open(other);
  await other.locator('[data-id="trip"]').click({ button: "right" });
  await other.getByText("Delete page", { exact: true }).click();
  await draft(page);
  await other.locator("[data-confirm-yes]").click();
  await other.evaluate(async () => (await import("./store.js")).drained());
  await expect(page.locator("[data-title]")).toHaveText("Harbor");
  await page.clock.runFor(301);
  await other.close();
  await open(page);
  expect(await saved(page)).toEqual({ text: null, snapshot: "", editor: harbor });
  await expect(page.locator('[data-id="trip"]')).toHaveCount(0);
});

async function abortWrites(page) {
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (value, key) {
      const request = put.call(this, value, key);
      if (key === "page:trip" || key === "library-doc") this.transaction.abort();
      return request;
    };
    window.restoreWrites = () => { IDBObjectStore.prototype.put = put; };
  });
}

test("a temporary IndexedDB abort recovers the fallback page and document on reopen", async ({ page }) => {
  await abortWrites(page);
  await draft(page);
  await page.clock.runFor(301);
  expect(await saved(page)).toEqual({ text: trip, snapshot: trip, editor: trip + "7" });
  expect(await page.evaluate(() => localStorage.getItem("omacus:page:trip"))).toBe(trip + "7");
  await reopen(page);
  await reopen(page);
});

test("the read-only recovery screen also prefers a pending write to an older primary", async ({ page }) => {
  await abortWrites(page);
  await page.evaluate(async () => (await import("./store.js")).set("page:trip", "Newer fare"));
  await page.route("**/app/app.js", route => route.abort());
  await page.reload();
  await page.evaluate(() => window.omacusShowStored());
  await expect(page.locator("[data-boot-body]")).toHaveText("Newer fare");
});

test("a newer primary save supersedes a fallback even without a storage mirror", async ({ page }) => {
  await abortWrites(page);
  await draft(page);
  await page.clock.runFor(301);
  await page.evaluate(async () => {
    const store = await import("./store.js");
    await store.drained();
    window.restoreWrites();
    Object.defineProperty(navigator.storage, "persist", { value: async () => true });
    await store.requestPersist();
    document.querySelector(".cm-content").focus();
  });
  await page.keyboard.press("8");
  await page.clock.runFor(301);
  const latest = trip + "78";
  expect(await saved(page)).toEqual({ text: latest, snapshot: latest, editor: latest });
  await open(page);
  expect(await saved(page)).toEqual({ text: latest, snapshot: latest, editor: latest });
});

test("a reset after a degraded save does not bring back a page", async ({ page }) => {
  await abortWrites(page);
  await draft(page);
  await page.clock.runFor(301);
  await page.evaluate(async () => (await import("./store.js")).reset());
  await open(page);
  expect(await saved(page)).toMatchObject({ text: null, snapshot: "" });
  await expect(page.locator("[data-title]")).toHaveText("Welcome to Omacus");
});

test("an older write finishing after removal cannot repopulate the mirror", async ({ page }) => {
  await page.evaluate(async () => {
    const store = await import("./store.js");
    await Promise.all([store.set("page:trip", "obsolete"), store.remove("page:trip")]);
  });
  await open(page);
  expect((await saved(page)).text).toBeNull();
});

test("an aborted page removal is retried without reviving its fallback", async ({ page }) => {
  await abortWrites(page);
  await page.evaluate(async () => {
    const store = await import("./store.js");
    await store.set("page:trip", "obsolete");
    const remove = IDBObjectStore.prototype.delete;
    IDBObjectStore.prototype.delete = function (key) {
      const request = remove.call(this, key);
      if (key === "page:trip") this.transaction.abort();
      return request;
    };
    await store.remove("page:trip");
  });
  await open(page);
  expect((await saved(page)).text).toBeNull();
});

test("a blocked mirror still permits IndexedDB and a failed write rejects cleanly", async ({ page }) => {
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.evaluate(async () => {
    Storage.prototype.setItem = () => { throw new DOMException("Full", "QuotaExceededError"); };
    const store = await import("./store.js");
    await store.set("page:trip", "primary");
  });
  await abortWrites(page);
  await expect(page.evaluate(async () => (await import("./store.js")).set("page:trip", "failed"))).rejects.toThrow("storage");
  await open(page);
  expect((await saved(page)).text).toBe("primary");
  expect(errors).toEqual([]);
});

test("a failed overlapping edit cannot revive an older fallback over a completed write", async ({ page }) => {
  await abortWrites(page);
  const result = await page.evaluate(async () => {
    const store = await import("./store.js");
    await store.set("page:trip", "fallback");
    window.restoreWrites();
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (value, key) {
      const request = put.call(this, value, key);
      if (value === "failed") this.transaction.abort();
      return request;
    };
    Storage.prototype.setItem = () => { throw new DOMException("Full", "QuotaExceededError"); };
    const writes = await Promise.allSettled([store.set("page:trip", "primary"), store.set("page:trip", "failed")]);
    return writes.map(write => write.status);
  });
  expect(result).toEqual(["fulfilled", "rejected"]);
  await open(page);
  expect((await saved(page)).text).toBe("primary");
});
