import { expect, test } from "@playwright/test";

test.use({ serviceWorkers: "block", viewport: { width: 980, height: 600 } });

const row = (page, id) => page.locator(`.side-row[data-id="${id}"]`);
const sheet = page => page.locator("[data-item-sheet]");
const field = page => sheet(page).locator("input");
const save = page => sheet(page).locator("[data-item-actions] .primary");
const undo = page => page.locator("[data-toast] button");
const pageNode = id => ({ type: "page", id });
const folder = (id, name, ...children) => ({ type: "folder", id, name, collapsed: false, children });
const pages = {
  draft: "# Zoo estimate\nseats = 4\nseats * 21",
  costs: "# Budget\ncost = 32",
  pier: "# Budget\nrent = 145",
  math: "18 * 24\nsubtotal = prev",
  ledger: "# Sales\n@costs.cost * 2",
};
const tree = [
  folder("spring", "Spring", pageNode("draft"), pageNode("costs"), folder("bills", "Bills", pageNode("math"))),
  folder("west", "West pier", pageNode("pier")),
  pageNode("ledger"),
];

async function option(page, id, name) {
  await row(page, id).locator(".row-more").click();
  await page.getByRole("menuitem", { name, exact: true }).click();
}

async function stored(page, key) {
  return page.evaluate(async key => {
    const store = await import("/app/store.js");
    await store.drained();
    return store.get(key);
  }, key);
}

async function index(page) {
  return JSON.parse(await stored(page, "index"));
}

async function editor(page, edit = false) {
  return page.evaluate(async edit => {
    const { EditorView } = await import("/app/editor.js");
    const view = EditorView.findFromDOM(document.querySelector(".cm-content"));
    if (edit) view.dispatch({ changes: { from: view.state.doc.length, insert: "\n// still writing" }, selection: { anchor: 16, head: 21 } });
    const { anchor, head } = view.state.selection.main;
    return { text: view.state.doc.toString(), anchor, head };
  }, edit);
}

async function newFolder(page) {
  await page.locator("[data-side-create-toggle]").click();
  await page.locator("[data-side-create] [data-action=new-folder]").click();
}

test.beforeEach(async ({ page }) => {
  await page.route("https://**", route => route.abort());
  await page.addInitScript(({ pages, tree }) => {
    if (sessionStorage.seeded) return;
    sessionStorage.seeded = "1";
    const order = Object.keys(pages);
    const handles = Object.fromEntries(order.map(id => [id, id]));
    localStorage.setItem("omacus:index", JSON.stringify({ order, tree, handles, active: "draft", seeded: true }));
    for (const [id, text] of Object.entries(pages)) localStorage.setItem("omacus:page:" + id, text);
  }, { pages, tree });
  await page.goto("/app/");
  await page.waitForSelector(".cm-content");
});

test("a row keeps its identity after reorder; rename preserves the open selection, formula and handle", async ({ page }) => {
  await page.evaluate(() => {
    const schedule = window.setTimeout;
    window.setTimeout = (fn, ms, ...args) => schedule(fn, fn.name === "flushSave" ? 60000 : ms, ...args);
  });
  const draft = await editor(page, true);
  const more = row(page, "math").locator(".row-more");
  await more.press("Enter");
  await expect(page.locator("[data-row-menu]")).toContainText("Spring / Bills · @math");
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem", { name: "Move to…" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(more).toBeFocused();
  await option(page, "math", "Rename page…");
  await field(page).fill("Venue");
  await page.evaluate(async () => {
    const store = await import("/app/store.js");
    const data = JSON.parse(store.get("index"));
    data.tree.reverse();
    dispatchEvent(new StorageEvent("storage", { key: "omacus:index", newValue: JSON.stringify(data) }));
  });
  await field(page).press("Enter");
  await expect(row(page, "math")).toHaveText("Venue");
  expect(await stored(page, "page:math")).toBe("# Venue\n" + pages.math);
  expect((await index(page)).handles.math).toBe("math");
  expect(await editor(page)).toEqual(draft);
  await option(page, "costs", "Rename page…");
  await field(page).fill("New name");
  await save(page).click();
  await expect(row(page, "costs")).toHaveText("New name");
  expect(await stored(page, "page:costs")).toBe("# New name\ncost = 32");
  expect(await stored(page, "page:ledger")).toBe(pages.ledger);
  expect(await stored(page, "page:draft")).toBe(draft.text);
  await page.reload();
  await expect(row(page, "math")).toHaveText("Venue");
  expect((await editor(page)).text).toBe(draft.text);
});

test("layout and direct folder order are local, reversible and stable across reload", async ({ page }) => {
  await option(page, "costs", "Page settings…");
  await sheet(page).getByText("Inline", { exact: true }).click();
  await save(page).click();
  await expect(page.locator("body")).not.toHaveClass(/answers-inline/);
  await option(page, "spring", "Folder settings…");
  await sheet(page).getByText("A–Z").click();
  await save(page).click();
  await expect(row(page, "spring").locator("+ .side-row")).toHaveAttribute("data-id", "bills");
  await row(page, "costs").locator(".side-name").click();
  await expect(page.locator("body")).toHaveClass(/answers-inline/);
  await index(page);
  await page.reload();
  await expect(page.locator("body")).toHaveClass(/answers-inline/);
  await expect(row(page, "spring").locator("+ .side-row")).toHaveAttribute("data-id", "bills");
  await option(page, "spring", "Folder settings…");
  await sheet(page).getByText("Manual").click();
  await save(page).click();
  await expect(row(page, "spring").locator("+ .side-row")).toHaveAttribute("data-id", "draft");
  expect((await index(page)).tree).toEqual(tree);
  await option(page, "costs", "Page settings…");
  await sheet(page).getByRole("button", { name: "App default" }).click();
  await save(page).click();
  await expect(page.locator("body")).not.toHaveClass(/answers-inline/);
});

test("rename the current page without overwriting the note or moving a body selection", async ({ page }) => {
  const before = await editor(page, true);
  await option(page, "draft", "Rename page…");
  await field(page).press("Shift+Tab");
  await expect(save(page)).toBeFocused();
  await save(page).press("Tab");
  await expect(field(page)).toBeFocused();
  await field(page).fill("Zoo estimate updated");
  await save(page).click();
  await expect(row(page, "draft")).toHaveText("Zoo estimate updated");
  const after = await editor(page);
  expect(after.text).toBe(before.text.replace("Zoo estimate", "Zoo estimate updated"));
  expect(after.text.slice(after.anchor, after.head)).toBe(before.text.slice(before.anchor, before.head));
  expect(await stored(page, "page:draft")).toBe(after.text);
});

test("the app example shows the default while a page, preview and print keep their override", async ({ page }) => {
  await option(page, "draft", "Page settings…");
  await sheet(page).getByRole("button", { name: "Inline" }).click();
  await save(page).click();
  await expect(sheet(page)).toBeHidden();
  await page.keyboard.press("Control+,");
  const sample = page.locator(".answer-example div").first();
  await expect(page.getByRole("radio", { name: "Column" })).toBeChecked();
  await expect(sample).toHaveCSS("justify-content", "space-between");
  await page.keyboard.press("Control+\\");
  await expect(page.getByRole("radio", { name: "Inline" })).toBeChecked();
  await expect(sample).toHaveCSS("justify-content", "start");
  await page.getByRole("radio", { name: "Column" }).click();
  await page.keyboard.press("Escape");
  await expect(page.locator("body")).toHaveClass(/answers-inline/);
  await page.keyboard.press("Control+p");
  const line = page.locator(".md p.line:has(.pill)").first();
  await expect(line).toHaveCSS("display", "block");
  await page.emulateMedia({ media: "print" });
  await expect(line).toHaveCSS("display", "block");
  await page.emulateMedia({ media: "screen" });
  await page.keyboard.press("Escape");
  await row(page, "costs").locator(".side-name").click();
  await expect(page.locator("body")).not.toHaveClass(/answers-inline/);
});

test("another row’s preview and print use its layout without restyling the open draft", async ({ page }) => {
  for (const [id, choice] of [["draft", "Inline"], ["math", "Column"]]) {
    await option(page, id, "Page settings…");
    await sheet(page).getByRole("button", { name: choice }).click();
    await save(page).click();
  }
  for (const [target, display] of [["math", "grid"], ["draft", "block"]]) {
    const before = await editor(page);
    await option(page, target, "Preview & share…");
    const line = page.locator(".md p.line:has(.pill)").first();
    await expect(line).toContainText(target === "math" ? "18 * 24" : "seats");
    for (const media of ["screen", "print"]) {
      await page.emulateMedia({ media });
      await expect(line).toHaveCSS("display", display);
      await expect(line.locator(".pill")).toHaveCSS("margin-left", display === "grid" ? "0px" : /^[1-9]/);
    }
    await page.emulateMedia({ media: "screen" });
    await page.keyboard.press("Escape");
    await expect(row(page, target).locator(".row-more")).toBeFocused();
    expect(await editor(page)).toEqual(before);
    expect(await page.locator("body").evaluate(body => body.classList.contains("answers-inline"))).toBe(display === "grid");
    if (target === "math") await row(page, target).locator(".side-name").click();
  }
});

test("handle changes target the named page and eligible references, not the draft", async ({ page }) => {
  const draft = await editor(page, true);
  await option(page, "costs", "Page settings…");
  await sheet(page).getByText("Change…").click();
  await expect(page.locator("[data-handle-input]")).toHaveValue("costs");
  await page.locator("[data-handle-input]").fill("pier");
  await page.locator("[data-handle-save]").click();
  await expect(page.locator("[data-handle-note]")).toHaveClass(/handle-error/);
  await page.locator("[data-handle-input]").fill("rates");
  await page.locator("[data-handle-save]").click();
  await expect(sheet(page)).toContainText("@rates");
  await page.keyboard.press("Escape");
  expect(await stored(page, "page:ledger")).toBe("# Sales\n@rates.cost * 2");
  expect((await index(page)).handles).toMatchObject({ draft: "draft", costs: "rates" });
  expect(await editor(page)).toEqual(draft);
  await undo(page).click();
  expect(await stored(page, "page:ledger")).toBe(pages.ledger);
  expect((await index(page)).handles.costs).toBe("costs");
});

test("create and move validates destination and reverses both without touching edits", async ({ page }) => {
  await option(page, "pier", "Move to…");
  await sheet(page).getByText("New folder…").click();
  await field(page).fill("   ");
  await save(page).click();
  await expect(sheet(page)).toContainText("Enter a folder name");
  await field(page).fill(" sPRing ");
  await save(page).click();
  await expect(sheet(page)).toContainText("already has");
  await sheet(page).getByText("Back").click();
  await sheet(page).getByText("Cancel").click();
  expect((await index(page)).tree).toEqual(tree);
  await option(page, "pier", "Move to…");
  await sheet(page).getByText("New folder…").click();
  await field(page).fill("Quotes");
  await expect(sheet(page).locator("option")).toHaveCount(3);
  await sheet(page).locator("select").selectOption("spring");
  await expect(sheet(page).locator(".item-route")).toContainText("Spring");
  await save(page).click();
  await expect(undo(page)).toBeVisible();
  const moved = await index(page);
  expect(moved.active).toBe("draft");
  expect(moved.tree[0].children[0]).toMatchObject({ name: "Quotes", children: [pageNode("pier")] });
  const draft = await editor(page, true);
  await undo(page).click();
  await expect(page.locator(".side-name", { hasText: "Quotes" })).toHaveCount(0);
  expect((await index(page)).tree).toEqual(tree);
  expect(await editor(page)).toEqual(draft);
});

test("remove keeps children one level up and delete separately trashes them", async ({ page }) => {
  await option(page, "spring", "Remove folder…");
  await expect(sheet(page)).toContainText("Move everything up to On this device");
  await sheet(page).getByRole("button", { name: "Remove folder" }).click();
  await expect(row(page, "spring")).toHaveCount(0);
  expect((await index(page)).tree).toEqual([...tree[0].children, ...tree.slice(1)]);
  await undo(page).click();
  await expect(row(page, "spring")).toBeVisible();
  expect((await index(page)).tree).toEqual(tree);
  await option(page, "west", "Delete folder and pages…");
  await expect(sheet(page)).toContainText("1 page goes to Recently deleted");
  await sheet(page).getByRole("button", { name: "Delete folder and pages" }).click();
  await expect(row(page, "pier")).toHaveCount(0);
  expect(JSON.parse(await stored(page, "trash"))[0]).toMatchObject({ id: "pier", handle: "pier", text: pages.pier });
  await undo(page).click();
  await expect(row(page, "pier")).toBeVisible();
  expect((await index(page)).active).toBe("draft");
});

test("a conflicting folder prevents promotion, and Undo never discards a later move", async ({ page }) => {
  await newFolder(page);
  await field(page).fill(" bills ");
  await save(page).click();
  await expect(page.locator(".empty-folder")).toBeVisible();
  await option(page, "spring", "Remove folder…");
  await expect(sheet(page)).toContainText("same name");
  await expect(sheet(page).getByRole("button", { name: "Remove folder" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await option(page, "costs", "Move up");
  await undo(page).click();
  await expect(page.locator("[data-toast]")).toContainText("Nothing was undone");
  const current = await index(page);
  expect(current.tree[0].name).toBe("bills");
  expect(current.tree[1].children[0].id).toBe("costs");
});

test("a failed write keeps its input and does not leave a duplicate", async ({ page }) => {
  await newFolder(page);
  await field(page).fill("Books");
  await page.evaluate(() => {
    const put = IDBObjectStore.prototype.put;
    const set = Storage.prototype.setItem;
    IDBObjectStore.prototype.put = function(value, key) {
      if (key === "index") throw new Error("full");
      return put.apply(this, arguments);
    };
    Storage.prototype.setItem = function(key) {
      if (key === "omacus:index") throw new Error("full");
      return set.apply(this, arguments);
    };
    window.restoreWrites = () => { IDBObjectStore.prototype.put = put; Storage.prototype.setItem = set; };
  });
  await save(page).click();
  await expect(sheet(page)).toContainText("Couldn't save");
  await expect(field(page)).toHaveValue("Books");
  await page.evaluate(() => window.restoreWrites());
  await save(page).click();
  await expect(page.locator(".side-name", { hasText: "Books" })).toHaveCount(1);
  await index(page);
  await page.reload();
  await expect(page.locator(".side-name", { hasText: "Books" })).toHaveCount(1);
});

test("New from the collapsed rail opens usable choices for the right vault and parent", async ({ page }) => {
  await page.setViewportSize({ width: 820, height: 670 });
  await page.route("**/app/sync.js", route => route.fulfill({
    contentType: "text/javascript",
    body: `export function mountSync(api) {
      api.setSyncPlaces({ vaultName: "Notebook", localIds: ["ledger"], move(ids, vault) {
        globalThis.moved = { ids, vault };
      } });
    }`,
  }));
  await page.reload();
  await expect(page.locator("[data-vault-label]")).toHaveText("All pages");
  const rail = page.locator(".rail [data-action=new]");
  const choices = page.locator("[data-side-create]");
  const open = async () => {
    if (!await rail.isVisible()) await page.keyboard.press("Control+b");
    await rail.click();
    await expect(choices.getByText("New page in Notebook")).toBeFocused();
  };
  await open();
  await choices.getByText("New folder in Notebook").click();
  await field(page).fill("Paperwork");
  await sheet(page).locator("select").selectOption("west");
  await save(page).click();
  await page.locator(".empty-folder").getByText("New page", { exact: true }).click();
  await field(page).fill("Receipt");
  await save(page).click();
  const receipt = await index(page);
  expect(receipt.tree.find(node => node.id === "west").children[0]).toMatchObject({
    name: "Paperwork", children: [pageNode(receipt.active)],
  });
  expect(await stored(page, "page:" + receipt.active)).toBe("# Receipt\n");
  await open();
  await choices.getByText("New page on this device").click();
  expect(await page.evaluate(() => globalThis.moved)).toEqual({ ids: [(await index(page)).active], vault: false });
});

test("locked pages stay concealed and cannot lose protection on move or removal", async ({ page }) => {
  await option(page, "west", "Lock…");
  await page.locator("[data-lock-password]").fill("test-only-password");
  await page.locator("[data-lock-confirm]").fill("test-only-password");
  await page.locator("[data-lock-yes]").click();
  await expect(row(page, "pier")).toHaveText("Locked page");
  await option(page, "pier", "Page settings…");
  await expect(sheet(page)).not.toContainText("@pier");
  await expect(sheet(page)).not.toContainText("Budget");
  await page.keyboard.press("Escape");
  await option(page, "west", "Remove folder…");
  await expect(sheet(page)).toContainText("password protected");
  await expect(sheet(page).getByRole("button", { name: "Remove folder" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await option(page, "pier", "Move to…");
  await sheet(page).getByText("Spring", { exact: true }).click();
  await expect(sheet(page)).toContainText("password protection");
  expect(await stored(page, "page:pier")).toMatch(/^OMACUS-LOCK/);
  await page.keyboard.press("Escape");
  await option(page, "pier", "Unlock…");
  await page.locator("[data-lock-password]").fill("test-only-password");
  await page.locator("[data-lock-yes]").click();
  await option(page, "pier", "Rename page…");
  await field(page).fill("Private bill");
  await save(page).click();
  await expect(row(page, "pier")).toHaveText("Private bill");
  expect((await index(page)).active).toBe("draft");
  expect(await stored(page, "page:pier")).not.toContain("Private bill");
  await option(page, "west", "Lock now");
  await expect(row(page, "pier")).toHaveText("Locked page");
  await expect(page.locator("body")).not.toContainText("Private bill");
});

test.describe("phone", () => {
  test.use({ isMobile: true, hasTouch: true, viewport: { width: 390, height: 490 } });
  test("named picker, one-tap Undo and creating a page in an empty folder", async ({ page }) => {
    await page.locator(".sheets-toggle").tap();
    await newFolder(page);
    await field(page).fill("Autumn");
    await save(page).tap();
    const empty = page.locator(".empty-folder");
    await empty.getByText("Move a page here…").tap();
    await expect(sheet(page)).toContainText("Autumn");
    await field(page).fill("Budget");
    await expect(sheet(page).locator(".item-group button")).toHaveCount(2);
    await sheet(page).getByText(/West pier · @pier/).tap();
    await expect(page.locator("[data-toast]")).toContainText("Moved Budget");
    expect((await index(page)).tree[0].children).toEqual([pageNode("pier")]);
    await undo(page).tap();
    await expect(empty).toBeVisible();
    await expect(page.locator("body")).toHaveClass(/drawer/);
    await empty.getByText("New page", { exact: true }).tap();
    await field(page).fill("Room quote");
    await save(page).tap();
    await expect(page.locator("body")).not.toHaveClass(/drawer/);
    await expect(page.locator(".cm-content")).toBeFocused();
    expect((await editor(page)).text).toBe("# Room quote\n");
    const opened = await index(page);
    expect(opened.tree[0].children).toEqual([pageNode(opened.active)]);
  });
});
