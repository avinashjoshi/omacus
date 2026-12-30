import { expect, test } from "@playwright/test";

test.use({ serviceWorkers: "block" });

test("a remote batch checks every page without reopening the document per page", async ({ page }) => {
  const initial = {
    harbor: "Harbor\nbread 2\nwater 3\nfare 1",
    ferry: "Ferry\npier 2",
    market: "Market\npears 4",
    ticket: "OMACUS-LOCK/1\nbody=sealed",
    mooring: "Only here",
    old: "Old page",
  };
  await page.addInitScript((pages) => {
    if (sessionStorage.seeded) return;
    sessionStorage.seeded = "1";
    localStorage.setItem("omacus:index", JSON.stringify({
      order: Object.keys(pages), active: "harbor", handles: { harbor: "dock" }, seeded: true,
    }));
    for (const [id, text] of Object.entries(pages)) localStorage.setItem("omacus:page:" + id, text);
  }, initial);
  await page.route("https://**", (route) => route.abort());
  await page.route("**/app/sync.js", (route) => route.fulfill({
    contentType: "text/javascript",
    body: "export function mountSync(api) { globalThis.testSync = api; }",
  }));
  await page.route("**/app/pkg/omacus_web.js", (route) => route.fulfill({
    contentType: "text/javascript",
    body: `
      import * as engine from "./omacus_web.js?real";
      export * from "./omacus_web.js?real";
      export { default } from "./omacus_web.js?real";
      const count = (name) => (...args) => {
        globalThis.pageReads?.push(name);
        return engine[name](...args);
      };
      export const docSnapshot = count("docSnapshot");
      export const docApply = count("docApply");
      export const docMergeDisk = count("docMergeDisk");
      export const docRemove = count("docRemove");
      export const docBatch = count("docBatch");
    `,
  }));
  await page.goto("/app/");
  await page.waitForFunction(() => !!globalThis.testSync);
  const incoming = [
    ["market", "Market\npears 7"], ["harbor", "Harbor\nbread 5\nwater 3\nfare 1"],
    ["ferry", "Ferry\npier 8\n"], ["ticket", initial.ticket], ["mooring", "Elsewhere"],
    ["crossing", "Crossing\nfare 3"],
  ];
  const { reads, conflicts, caret } = await page.evaluate(async (incoming) => {
    const { EditorView } = await import("/app/editor.js");
    const { docMigrate, docApply, docMergeDisk, docConflicts } = await import("/app/pkg/omacus_web.js");
    const { pages } = await testSync.snapshot();
    const doc = docMigrate(JSON.stringify({ pages: pages.map(([id, text]) => ({ id, text })) }));
    let next = docApply(doc, "harbor", incoming[1][1]);
    next = docMergeDisk(next, "market", incoming[0][1], "Market\npears 6");
    const conflicts = docConflicts(next);
    const editor = EditorView.findFromDOM(document.querySelector(".cm-content"));
    const end = editor.state.doc.length;
    editor.dispatch({ changes: { from: end, insert: "7" }, selection: { anchor: end + 1 } });
    await testSync.snapshot();
    globalThis.pageReads = [];
    await testSync.apply(next, incoming, pages, ["mooring"], ["old"]);
    return { reads: globalThis.pageReads, conflicts, caret: editor.state.selection.main.head };
  }, incoming);
  await page.reload();
  await page.waitForFunction(() => !!globalThis.testSync);
  const saved = await page.evaluate(async () => {
    const { docSnapshot, docConflicts } = await import("/app/pkg/omacus_web.js");
    const { get } = await import("/app/store.js");
    const { doc, pages } = await testSync.snapshot();
    return {
      pages, snapshots: pages.map(([id]) => [id, docSnapshot(doc, id)]), conflicts: docConflicts(doc),
      handle: JSON.parse(get("index")).handles.harbor, removed: docSnapshot(doc, "old"),
    };
  });
  incoming[1][1] += "7";
  incoming[4][1] = initial.mooring;
  expect(caret).toBe(incoming[1][1].length);
  expect(saved.pages).toEqual(incoming);
  expect(saved.snapshots).toEqual(incoming);
  expect(saved.removed).toBe("");
  expect(saved.handle).toBe("dock");
  expect(JSON.parse(conflicts)).toHaveLength(1);
  expect(saved.conflicts).toBe(conflicts);
  expect(reads).toEqual(["docBatch"]);
});
