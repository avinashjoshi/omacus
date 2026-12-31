// app.omacus.com: the notepad calculator in the browser. The math is the desktop
// app's own engine, compiled to WebAssembly (pkg/, built from web/ in the repo).
// Pages live in this browser's IndexedDB; a share link carries a page in the
// part after "#", which browsers never send to the server.

import init, {
  Calc, shareEncode, shareDecode, layoutAnswers, realignMap, pageMarks, previewBlocks, variables, wordKind,
  bindingAt, renameVariable, definitionChange, pageRefAt, referencedHandles, rewriteVarRefs, renameBlurb, propagateRename, propagateHandle,
  lockCreate, lockWrap, lockSeal, lockOpen, lockUnwrap, lockOpenPassword, lockIs,
  docMigrate, docSnapshot, docApply, docMergeDisk, docConflicts, docPick, docRemove, docSetFolders, docUnion,
  docNoteState, docNoteSeen, docState, docBatch,
  appVersion,
} from "./pkg/omacus_web.js";
import { applyPresent, changedSpan, structuralState, WEB_THEMES } from "./library-state.mjs";
import { APP_VERSION } from "./version.js";
import {
  EditorState, StateField, StateEffect, RangeSetBuilder, Prec, EditorView, Decoration, WidgetType, keymap, hoverTooltip,
  defaultKeymap, history as undoHistory, historyKeymap, autocompletion, acceptCompletion, closeCompletion,
  moveCompletionSelection, startCompletion, completionStatus,
} from "./editor.js";
import {
  appendMissing, canNest, coveringLock, createFolder, expandFolder, expandTo, folderOf, folders, freshName, fromPages,
  insertNode, moveSibling, pageIds, pagesUnder, place, removeNode, renameFolder, sanitize, siblingEnds, syncedTree, toggleFolder,
  validDrop,
  entryOf, nameTaken, pageTitleEdit, promoteContents, visible,
} from "./tree.js";
import { command, itemIcon, itemLabel, part, placeRowMenu, segments, swallowDrawerTap } from "./layer.js";
import {
  ready as storeReady, get as storeGet, set as storeSet, remove as storeRemove, adopt as storeAdopt,
  drained as storeDrained, keys as storeKeys, persistGranted, reset as storeReset, selfTab, PREFIX, CHANNEL, RESET_NOTICE,
} from "./store.js";
import { mountSync } from "./sync.js";
import { captureSyncLink } from "./sync-link.mjs";
import { allocateHandle, freshLibrary, seedAction } from "./seed.js";
import { backupEntries, mergeBackup, parseBackup, unzipNamed, zipBytes } from "./backup.js";

// Set before any await, so a failed import never looks like a slow start.
globalThis.__omacusBooted = true;
const bootFail = document.querySelector("[data-boot-fail]");
if (bootFail) bootFail.hidden = true;
const bootLoading = document.querySelector("[data-loading]");
if (bootLoading) bootLoading.hidden = false;

document.documentElement.dataset.runningVersion = APP_VERSION;
const versionLink = document.querySelector("[data-app-version]");
if (versionLink) versionLink.textContent = `omacus v${APP_VERSION}`;

const WASM = new URL("pkg/omacus_web_bg.wasm", import.meta.url).href;
const WORKER = new URL("./worker.js", import.meta.url).href;
const RATES_URL = "https://open.er-api.com/v6/latest/USD";
// Units per 1 USD, so the welcome page can answer ¥ before the live rates arrive.
const FALLBACK_RATES = {
  USD: 1,
  EUR: 0.92,
  GBP: 0.78,
  JPY: 150,
  CAD: 1.36,
  AUD: 1.52,
  INR: 83,
  CNY: 7.2,
  CHF: 0.88,
  KRW: 1350,
};
const RATES_MAX_AGE = 12 * 60 * 60 * 1000;
const KEYWORDS = new Set(["prev", "sum", "total", "avg", "average", "mean", "min", "max", "today", "now",
  "tomorrow", "yesterday", "plus", "minus", "times", "mod"]);
const HINT_IDLE = 600;

const WELCOME = `# Welcome to Omacus
// Write math the way you'd write a note. Answers appear on the right.
// The Examples folder has a few short pages. Monthly budget reads @trip.total.

Flights: 4 * $1,180
Hotel ¥68,000 * 5 in USD
total
each = prev / 4

6pm PST in Tokyo
15% off $1,299
18% tip on $62
$84 split 3 ways
3.5 km in miles
4 GB at 100 Mbps
days until Christmas
#ff8800 in hsl

// Click an answer to copy it. Share link sends this page to anyone.
`;

// Embedded in omacus.com's homepage (/app/?embed#v1.…): just the editor, on the sheet
// in the link, with nothing read from or saved to this browser's sheets.
const EMBED = new URLSearchParams(location.search).has("embed");

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const el = {
  page: document.body,
  host: $("[data-text]"),
  editor: $("[data-editor]"),
  sheets: $("[data-sheets]"),
  title: $("[data-title]"),
  shared: $("[data-shared]"),
  toast: $("[data-toast]"),
  menu: $("[data-menu]"),
  menuButton: $("[data-menu-button]"),
  importInput: $("[data-import]"),
  loading: $("[data-loading]"),
  empty: $("[data-empty]"),
  deleted: $("[data-deleted]"),
  confirm: $("[data-confirm]"),
  confirmText: $("[data-confirm-text]"),
  pick: $("[data-pick]"),
  pickTitle: $("[data-pick-title]"),
  pickDetail: $("[data-pick-detail]"),
  pickLines: $("[data-pick-lines]"),
  pickOurs: $("[data-pick-ours]"),
  pickTheirs: $("[data-pick-theirs]"),
  pickKeep: $("[data-pick-keep]"),
  pickOther: $("[data-pick-other]"),
  handleDialog: $("[data-handle]"),
  handleTitle: $("[data-handle-title]"),
  handleInput: $("[data-handle-input]"),
  handleNote: $("[data-handle-note]"),
  workspace: $("[data-workspace]"),
  editor: $("[data-editor]"),
  preview: $("[data-preview]"),
  previewTitle: $("[data-preview-title]"),
  previewBody: $("[data-preview-body]"),
  settings: $("[data-settings]"),
  pagePreview: $("[data-page-preview]"),
  pagePreviewBody: $("[data-page-preview-body]"),
  item: $("[data-item-sheet]"),
  syncMove: $("[data-sync-move]"),
  syncMoveTitle: $("[data-sync-move-title]"),
  syncMoveDetail: $("[data-sync-move-detail]"),
  switcher: $("[data-switcher]"),
  switcherQuery: $("[data-switcher-query]"),
  switcherHits: $("[data-switcher-hits]"),
  rowMenu: $("[data-row-menu]"),
  lock: $("[data-lock]"),
  lockTitle: $("[data-lock-title]"),
  lockDetail: $("[data-lock-detail]"),
  lockCurrent: $("[data-lock-current]"),
  lockPassword: $("[data-lock-password]"),
  lockConfirm: $("[data-lock-confirm]"),
  lockError: $("[data-lock-error]"),
  lockYes: $("[data-lock-yes]"),
  gate: $("[data-lock-gate]"),
  gatePassword: $("[data-gate-password]"),
  gateError: $("[data-gate-error]"),
};

// pageMarks and variables throw until init() finishes. The editor is created first.
let engineReady = false;

let calc;
let results = [];
// The text `results` were worked out for (the editor may be ahead of it), and whether
// they're all of that text's answers, fresh (not some still on their way).
let resultsText = "";
let resultsExact = false;
const state = { order: [], active: null, texts: new Map(), shared: null, tree: [], handles: new Map() };
// Password lock is a hook for a feature that has not landed. Nothing sets this.
// A reference to a locked page shows "🔒 locked" instead of the value.
// Plaintext and content keys stay in memory. Storage only ever sees ciphertext
// for a locked page. `plains` is the open text; `pageKeys` is an individual lock.
const plains = new Map();
const pageKeys = new Map();
const folderKeys = new Map();
let lastInput = Date.now();
let pendingNew = null;

const LOCKED_PAGE = "Locked page";
// Sidebar glyphs are real SVG nodes. Parsing a markup string is a TrustedHTML
// sink, and the page has no policy that would accept one.

function noteActivity() {
  lastInput = Date.now();
}

function isLock(text) {
  return typeof text === "string" && text.startsWith("OMACUS-LOCK/1\n");
}

function wrapOfStored(text) {
  if (!isLock(text)) return null;
  const fields = {};
  for (const line of text.split("\n")) {
    const at = line.indexOf("=");
    if (at > 0) fields[line.slice(0, at)] = line.slice(at + 1);
  }
  if (!fields.salt || !fields.wrap || !fields.key) return null;
  return {
    salt: fields.salt,
    nonce: fields.wrap,
    wrapped: fields.key,
    memory_kib: Number(fields.m) || 19 * 1024,
    iterations: Number(fields.t) || 2,
    lanes: Number(fields.p) || 1,
  };
}

function sameWrap(a, b) {
  return !!a && !!b && a.salt === b.salt && a.nonce === b.nonce && a.wrapped === b.wrapped;
}

function treeHasWrap(wrap) {
  const walk = (list) => {
    for (const node of list ?? []) {
      if (node?.type !== "folder") continue;
      if (sameWrap(wrap, node.lock)) return true;
      if (walk(node.children)) return true;
    }
    return false;
  };
  return walk(state.tree);
}

function individualLock(id) {
  const wrap = wrapOfStored(state.texts.get(id) ?? "");
  if (!wrap) return false;
  const cover = coveringLock(state.tree, id);
  if (cover) return !sameWrap(wrap, cover.lock);
  return !treeHasWrap(wrap);
}

function keyFor(id) {
  if (!individualLock(id)) {
    const cover = coveringLock(state.tree, id);
    if (cover && folderKeys.has(cover.id)) return folderKeys.get(cover.id);
  }
  return pageKeys.get(id) ?? null;
}

function wrapFor(id) {
  if (!individualLock(id)) {
    const cover = coveringLock(state.tree, id);
    if (cover?.lock) return cover.lock;
  }
  return wrapOfStored(state.texts.get(id) ?? "");
}

function pageConcealed(id) {
  if (!id || id === "shared") return false;
  if (plains.has(id)) return false;
  if (isLock(state.texts.get(id) ?? "")) return true;
  return !!coveringLock(state.tree, id);
}

function shownPlain(id) {
  if (plains.has(id)) return plains.get(id);
  const stored = state.texts.get(id) ?? "";
  return isLock(stored) ? "" : stored;
}

function pageLabel(id) {
  if (id === "shared") return heading(state.shared?.text ?? "");
  if (pageConcealed(id)) return LOCKED_PAGE;
  return heading(shownPlain(id));
}

function anyUnlocked() {
  if (folderKeys.size > 0) return true;
  for (const id of plains.keys()) {
    if (isLock(state.texts.get(id) ?? "") || coveringLock(state.tree, id)) return true;
  }
  return false;
}

// What Lock does for this page. A page with no password must ask for one.
// "relock" closes a lock this session already opened. "unlock" is a closed lock.
function pageLockChoice(id) {
  if (!id || id === "shared" || !pageIds(state.tree).includes(id)) return "none";
  const covered = !!(coveringLock(state.tree, id) && !individualLock(id));
  const own = isLock(state.texts.get(id) ?? "") && !covered;
  if (pageConcealed(id)) return "unlock";
  if (own || covered) return "relock";
  return "create";
}

function ownPageLock(id) {
  if (!id || id === "shared") return false;
  return isLock(state.texts.get(id) ?? "") && !(coveringLock(state.tree, id) && !individualLock(id));
}

function parseLockResult(raw) {
  try {
    return JSON.parse(raw);
  } catch {
    return { ok: false, error: "That lock could not be read." };
  }
}

function sealWith(key, wrap, plain, id) {
  if (!engineReady || !key || !wrap) return null;
  const out = parseLockResult(lockSeal(key, plain, JSON.stringify(wrap), id));
  return out.ok ? out.text : null;
}

function reseal(id, plain) {
  return sealWith(keyFor(id), wrapFor(id), plain, id);
}

function revealPage(id, key) {
  const stored = state.texts.get(id) ?? "";
  if (!isLock(stored)) {
    plains.set(id, stored);
    return true;
  }
  if (!key) return false;
  const out = parseLockResult(lockOpen(key, stored, id));
  if (!out.ok) return false;
  plains.set(id, out.text);
  return true;
}

function setFolderLock(id, lock) {
  const walk = (list) => {
    for (const node of list ?? []) {
      if (node?.type !== "folder") continue;
      if (node.id === id) {
        if (lock) node.lock = lock;
        else delete node.lock;
        return true;
      }
      if (walk(node.children)) return true;
    }
    return false;
  };
  return walk(state.tree);
}

function forgetPage(id) {
  plains.delete(id);
  pageKeys.delete(id);
  editorStates.delete(id);
}

function lockNow(quiet = false) {
  flushSave();
  if (["connect", "save-linked", "desktop", "update"].includes(el.confirm.dataset.mode)) {
    el.confirm.hidden = true;
    el.confirmText.textContent = "";
    sourceReview = null;
  }
  closeLock();
  closeRowMenu();
  closeItem();
  if (!el.handleDialog.hidden) closeHandleDialog(false);
  crossUndo = null;
  el.toast.replaceChildren();
  el.toast.hidden = true;
  plains.clear();
  pageKeys.clear();
  folderKeys.clear();
  editorStates.clear();
  if (pageConcealed(shownId)) shownId = null;
  closePagePreview();
  closeSwitcher();
  if (!quiet) {
    showSheet();
    renderSidebar();
    toast("Locked");
  }
  noteActivity();
}

function refuseConcealed() {
  if (state.active && state.active !== "shared" && pageConcealed(state.active)) {
    toast("Unlock this page first.");
    return true;
  }
  return false;
}

function applyPlace(id, spot) {
  const tree = structuredClone(state.tree);
  if (!place(tree, id, spot)) return false;
  const old = folderOf(state.tree, id);
  const parent = folderOf(tree, id);
  const node = entryOf(tree, id);
  if (old === parent && store.get("order:" + parent) === "az") {
    toast("Choose Manual in Folder settings to reorder pages.");
    return false;
  }
  if (coveringLock(state.tree, old)?.id !== coveringLock(tree, parent)?.id) {
    toast("This move would change folder password protection.");
    return false;
  }
  if (node.type === "folder" && nameTaken(tree, parent, node.name, id)) {
    toast("A folder here already has that name.");
    return false;
  }
  state.tree = tree;
  saveIndex();
  return true;
}

function closeLock() {
  if (el.lock) {
    el.lock.hidden = true;
    el.lockTitle.textContent = "";
    el.lockCurrent.value = el.lockPassword.value = el.lockConfirm.value = "";
  }
  pendingNew = null;
}

const PASSWORD_NUDGE = "Save this password in a password manager. A forgotten password can't be recovered.";

function openLock(mode, id) {
  if (!el.lock) return;
  closeMenu();
  closeRowMenu();
  closeSwitcher();
  el.lock.dataset.mode = mode;
  el.lock.dataset.id = id;
  const copy = {
    "create-page": ["Lock page", PASSWORD_NUDGE, "Lock"],
    "create-folder": ["Lock folder", `Protect pages without their own password. Folder names stay visible. ${PASSWORD_NUDGE}`, "Lock"],
    "unlock-page": ["Unlock page", "Enter the password to unlock this page.", "Unlock"],
    "unlock-folder": ["Unlock folder", "Enter the password to open the pages in this folder.", "Unlock"],
    "change-page": ["Change password", PASSWORD_NUDGE, "Change"],
    "change-folder": ["Change password", PASSWORD_NUDGE, "Change"],
    "remove-page": ["Remove lock", "Enter the password. The page stays on this device, without a lock.", "Remove lock"],
    "remove-folder": ["Remove lock", "Pages in this folder will be stored without a password.", "Remove lock"],
  }[mode] || ["Lock", PASSWORD_NUDGE, "Lock"];
  const node = entryOf(state.tree, id);
  if (el.lockTitle) el.lockTitle.textContent = node ? `${copy[0]} · ${entryName(node)}` : copy[0];
  if (el.lockDetail) el.lockDetail.textContent = copy[1];
  if (el.lockYes) {
    el.lockYes.textContent = copy[2];
    const remove = mode.startsWith("remove");
    el.lockYes.classList.toggle("primary", !remove);
    el.lockYes.classList.toggle("danger", remove);
  }
  const change = mode.startsWith("change");
  const remove = mode.startsWith("remove");
  if (el.lockCurrent) el.lockCurrent.hidden = !change;
  if (el.lockPassword) el.lockPassword.hidden = false;
  if (el.lockConfirm) el.lockConfirm.hidden = remove || mode.startsWith("unlock");
  for (const input of [el.lockCurrent, el.lockPassword, el.lockConfirm]) {
    if (input) input.value = "";
  }
  if (el.lockError) {
    el.lockError.hidden = true;
    el.lockError.textContent = "";
  }
  el.lock.hidden = false;
  // Drop a value card that was already open. The lock dialog is the only popup.
  view.dispatch({});
  const focus = change ? el.lockCurrent : el.lockPassword;
  focus?.focus();
}

function lockError(message) {
  if (!el.lockError) return;
  el.lockError.hidden = false;
  el.lockError.textContent = message;
}

function submitLock() {
  const mode = el.lock?.dataset.mode;
  const id = el.lock?.dataset.id;
  if (!mode || !id) return;
  const node = entryOf(state.tree, id);
  if (!node || !mode.endsWith("-" + node.type)) return lockError("That page or folder is gone.");
  if (!engineReady) {
    lockError("Still loading the engine.");
    return;
  }
  const password = el.lockPassword?.value ?? "";
  const confirm = el.lockConfirm?.value ?? "";
  const current = el.lockCurrent?.value ?? "";
  const needsMatch = mode === "create-page" || mode === "create-folder" || mode.startsWith("change");
  if (needsMatch && password !== confirm) {
    lockError("Those passwords don't match.");
    return;
  }
  let error = null;
  if (mode === "create-page") error = lockPage(id, password);
  else if (mode === "unlock-page") error = unlockPage(id, password);
  else if (mode === "create-folder") error = lockFolder(id, password);
  else if (mode === "unlock-folder") error = unlockFolder(id, password);
  else if (mode === "change-page") error = changePagePassword(id, current, password);
  else if (mode === "change-folder") error = changeFolderPassword(id, current, password);
  else if (mode === "remove-page") error = removePageLock(id, password);
  else if (mode === "remove-folder") error = removeFolderLock(id);
  if (error) {
    lockError(error);
    return;
  }
  const folder = pendingNew;
  const created = mode === "create-page" || mode === "create-folder";
  closeLock();
  if (created) {
    lockNow();
    return;
  }
  if (mode === "unlock-folder" && folder && entryOf(state.tree, folder.parent)?.type === "folder") {
    return createPage(folder.text, { parent: folder.parent });
  }
  saveIndex();
  showSheet();
  renderSidebar();
  noteActivity();
}

function lockPage(id, password) {
  if (coveringLock(state.tree, id)) return "This page is inside a locked folder.";
  const stored = state.texts.get(id) ?? "";
  if (isLock(stored)) return "This page is already locked.";
  const created = parseLockResult(lockCreate(password));
  if (!created.ok) return created.error;
  const plain = plains.get(id) ?? stored;
  const sealed = sealWith(created.key, created.wrap, plain, id);
  if (!sealed) return "That lock could not be read.";
  state.texts.set(id, sealed);
  plains.set(id, plain);
  pageKeys.set(id, created.key);
  saveSheet(id);
  return null;
}

function unlockPage(id, password) {
  const cover = coveringLock(state.tree, id);
  const wrap = wrapOfStored(state.texts.get(id) ?? "");
  if (cover && (!wrap || sameWrap(wrap, cover.lock))) return unlockFolder(cover.id, password);
  const opened = parseLockResult(lockOpenPassword(password, state.texts.get(id) ?? "", id));
  if (!opened.ok) return opened.error;
  plains.set(id, opened.text);
  pageKeys.set(id, opened.key);
  return null;
}

function changePagePassword(id, current, next) {
  if (!plains.has(id)) return "Unlock this page first.";
  const wrap = wrapOfStored(state.texts.get(id) ?? "");
  if (!wrap) return "This page isn't locked.";
  const check = parseLockResult(lockUnwrap(current, JSON.stringify(wrap)));
  if (!check.ok) return check.error;
  const key = pageKeys.get(id);
  if (!key) return "Unlock this page first.";
  const wrapped = parseLockResult(lockWrap(next, key));
  if (!wrapped.ok) return wrapped.error;
  const sealed = sealWith(key, wrapped.wrap, plains.get(id), id);
  if (!sealed) return "That lock could not be read.";
  state.texts.set(id, sealed);
  saveSheet(id);
  return null;
}

function removePageLock(id, password) {
  const stored = state.texts.get(id) ?? "";
  const cover = coveringLock(state.tree, id);
  if (cover && sameWrap(wrapOfStored(stored), cover.lock)) {
    return "The folder is locked. Remove that lock instead.";
  }
  if (!isLock(stored)) return "This page isn't locked.";
  const opened = parseLockResult(lockOpenPassword(password, stored, id));
  if (!opened.ok) return opened.error;
  // A wrong password never reaches here. An open page may have an edit that
  // is newer than the sealed copy; keep that text once the password checks out.
  const plain = plains.has(id) ? plains.get(id) : opened.text;
  state.texts.set(id, plain);
  forgetPage(id);
  saveSheet(id);
  return null;
}

function lockFolder(id, password) {
  if (!folders(state.tree).some((folder) => folder.id === id)) return "That folder is gone.";
  const self = coveringLock(state.tree, id);
  if (self?.id === id) return "This folder is already locked.";
  if (self) return "A folder around this one is already locked.";
  if (entryOf(state.tree, id).children.some(child => child.lock)) return "A subfolder already has its own password.";
  const created = parseLockResult(lockCreate(password));
  if (!created.ok) return created.error;
  setFolderLock(id, created.wrap);
  folderKeys.set(id, created.key);
  for (const pid of pagesUnder(state.tree, id)) {
    if (individualLock(pid)) continue;
    const stored = state.texts.get(pid) ?? "";
    if (isLock(stored) && !plains.has(pid)) continue;
    const plain = plains.has(pid) ? plains.get(pid) : stored;
    const sealed = sealWith(created.key, created.wrap, plain, pid);
    if (!sealed) continue;
    state.texts.set(pid, sealed);
    plains.set(pid, plain);
    pageKeys.delete(pid);
    saveSheet(pid);
  }
  return null;
}

function unlockFolder(id, password) {
  const cover = coveringLock(state.tree, id);
  if (!cover || cover.id !== id) return "This folder isn't locked.";
  const opened = parseLockResult(lockUnwrap(password, JSON.stringify(cover.lock)));
  if (!opened.ok) return opened.error;
  folderKeys.set(id, opened.key);
  for (const pid of pagesUnder(state.tree, id)) {
    if (individualLock(pid)) continue;
    revealPage(pid, opened.key);
  }
  return null;
}

function changeFolderPassword(id, current, next) {
  const cover = coveringLock(state.tree, id);
  if (!cover || cover.id !== id) return "This folder isn't locked.";
  const check = parseLockResult(lockUnwrap(current, JSON.stringify(cover.lock)));
  if (!check.ok) return check.error;
  const key = folderKeys.get(id);
  if (!key) return "Unlock this folder first.";
  const wrapped = parseLockResult(lockWrap(next, key));
  if (!wrapped.ok) return wrapped.error;
  setFolderLock(id, wrapped.wrap);
  for (const pid of pagesUnder(state.tree, id)) {
    if (individualLock(pid) || !plains.has(pid)) continue;
    const sealed = sealWith(key, wrapped.wrap, plains.get(pid), pid);
    if (!sealed) continue;
    state.texts.set(pid, sealed);
    saveSheet(pid);
  }
  return null;
}

function removeFolderLock(id) {
  const cover = coveringLock(state.tree, id);
  if (!cover || cover.id !== id) return "This folder isn't locked.";
  if (!folderKeys.has(id)) return "Unlock this folder first.";
  for (const pid of pagesUnder(state.tree, id)) {
    if (!sameWrap(wrapOfStored(state.texts.get(pid) ?? ""), cover.lock)) continue;
    if (!plains.has(pid)) continue;
    state.texts.set(pid, plains.get(pid));
    forgetPage(pid);
    saveSheet(pid);
  }
  folderKeys.delete(id);
  setFolderLock(id, null);
  return null;
}

function submitGate() {
  const id = state.active;
  if (!id || id === "shared") return;
  const error = unlockPage(id, el.gatePassword?.value ?? "");
  if (error) {
    if (el.gateError) {
      el.gateError.hidden = false;
      el.gateError.textContent = error;
    }
    return;
  }
  if (el.gatePassword) el.gatePassword.value = "";
  if (el.gateError) el.gateError.hidden = true;
  noteActivity();
  showSheet();
  renderSidebar();
  view?.focus();
}

function showGate() {
  if (el.gate) el.gate.hidden = false;
  if (el.editor) el.editor.hidden = true;
  if (el.pagePreview) el.pagePreview.hidden = true;
  pagePreviewOpen = false;
  if (pagesReady) el.gatePassword?.focus();
}

function hideGate() {
  if (el.gate) el.gate.hidden = true;
}

function onLockKey(e) {
  if (e.key !== "Enter") return;
  e.preventDefault();
  submitLock();
}
el.lockPassword?.addEventListener("keydown", onLockKey);
el.lockConfirm?.addEventListener("keydown", onLockKey);
el.lockCurrent?.addEventListener("keydown", onLockKey);
el.gatePassword?.addEventListener("keydown", (e) => {
  if (e.key !== "Enter") return;
  e.preventDefault();
  submitGate();
});
addEventListener("pointerdown", noteActivity, true);
addEventListener("keydown", noteActivity, true);
setInterval(() => {
  const minutes = settings.lockMinutes ?? 5;
  if (minutes > 0 && anyUnlocked() && Date.now() - lastInput >= minutes * 60 * 1000) lockNow();
}, 5000);

// ---------------------------------------------------------------------------------
// Storage: IndexedDB, with localStorage as the previous store and the fallback
// when persistent storage is denied. `storeReady()` runs before the first read.

const unconfirmed = new Map();

function trackLocalWrite(key, value, job) {
  if (key.startsWith("page:") || ["index", "library-doc", "trash", "settings", "folder-deletes"].includes(key)) {
    const write = { value, failed: false };
    unconfirmed.set(key, write);
    const finish = ok => {
      if (unconfirmed.get(key) !== write) return;
      if (ok) unconfirmed.delete(key);
      else write.failed = true;
    };
    job.then(finish, () => finish(false));
  }
  return job;
}

const store = {
  get: (key) => storeGet(key),
  set(key, value) {
    return trackLocalWrite(key, value, storeSet(key, value)).catch(() => {
      toast("Couldn't save: this browser's storage is full or turned off.");
      return false;
    });
  },
  remove: (key) => trackLocalWrite(key, null, storeRemove(key)),
  rollback(key, value) {
    storeAdopt(key, value);
    if (unconfirmed.has(key)) unconfirmed.set(key, { value, failed: true });
  },
};

// Colors live in site/css/tokens.css (data-app-theme). Auto follows this device.
const THEME_NOTES = {
  auto: "Follows this device's light or dark mode.",
  light: "A plain light theme.",
  dark: "A dark theme.",
  paper: "Warm paper, for reading in daylight.",
  dusk: "A blue night theme.",
};

function loadSettings() {
  try {
    const saved = JSON.parse(store.get("settings") || "null");
    const theme = ["auto", "light", "dark", "paper", "dusk"].includes(saved?.theme) ? saved.theme : "auto";
    let lockMinutes = Number(saved?.lockMinutes);
    if (!Number.isFinite(lockMinutes)) lockMinutes = 5;
    lockMinutes = Math.max(0, Math.min(240, Math.round(lockMinutes)));
    // Unset follows the device: a touch screen opens a page to read.
    const typeOnOpen = typeof saved?.typeOnOpen === "boolean" ? saved.typeOnOpen : null;
    return { theme, hideAnswers: !!saved?.hideAnswers, lockMinutes, typeOnOpen };
  } catch {
    return { theme: "auto", hideAnswers: false, lockMinutes: 5, typeOnOpen: null };
  }
}

// Whether opening a page puts the caret in it. On a touch screen that also
// brings up the keyboard, so there a page opens to read, and a tap on it
// starts editing. This is about this device, so it is not a synced setting.
function typeOnOpen() {
  return settings.typeOnOpen ?? !matchMedia("(pointer: coarse)").matches;
}

function focusOpenedPage() {
  if (typeOnOpen()) view.focus();
  else view.contentDOM.blur();
}

let settings = loadSettings();

function saveSettings() {
  store.set("settings", JSON.stringify(settings));
  noteSyncEdit();
}

function themeName() {
  if (settings.theme !== "auto") return settings.theme;
  return matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

// The first matching theme-color wins, so Auto keeps the light and dark tags
// and a chosen theme replaces them with the page background.
const themeColorDefaults = [...document.querySelectorAll('meta[name="theme-color"]')].map((meta) => ({
  content: meta.getAttribute("content") || "",
  media: meta.getAttribute("media") || "",
}));

function syncThemeChrome() {
  for (const meta of document.querySelectorAll('meta[name="theme-color"]')) meta.remove();
  const explicit = settings.theme !== "auto";
  const specs = explicit
    ? [{ content: getComputedStyle(document.documentElement).getPropertyValue("--app-bg").trim(), media: "" }]
    : themeColorDefaults;
  for (const spec of specs) {
    const meta = document.createElement("meta");
    meta.setAttribute("name", "theme-color");
    if (spec.media) meta.setAttribute("media", spec.media);
    meta.setAttribute("content", spec.content);
    document.head.appendChild(meta);
  }
  // black-translucent lets the page paint under the status bar and the home
  // indicator. The bar itself is a solid colour over that, so the clock is
  // not a blur. Dropping this tag insets the web view and leaves a band.
  let status = document.querySelector('meta[name="apple-mobile-web-app-status-bar-style"]');
  if (!status) {
    status = document.createElement("meta");
    status.setAttribute("name", "apple-mobile-web-app-status-bar-style");
    document.head.appendChild(status);
  }
  status.setAttribute("content", "black-translucent");
}

function applySharedPrefs(prefs) {
  if (!prefs || typeof prefs !== "object") return;
  let changed = false;
  if (typeof prefs.theme === "string" && WEB_THEMES.includes(prefs.theme) && prefs.theme !== settings.theme) {
    settings.theme = prefs.theme;
    changed = true;
  }
  if (typeof prefs.hideAnswers === "boolean" && prefs.hideAnswers !== !!settings.hideAnswers) {
    settings.hideAnswers = prefs.hideAnswers;
    changed = true;
  }
  if (Number.isFinite(prefs.lockMinutes)) {
    const minutes = Math.max(0, Math.min(240, Math.round(prefs.lockMinutes)));
    if (minutes !== settings.lockMinutes) {
      settings.lockMinutes = minutes;
      changed = true;
    }
  }
  if (!changed) return;
  saveSettings();
  applySettings();
}

function applySettings() {
  const name = themeName();
  document.documentElement.dataset.appTheme = name;
  applyAnswerLayout();
  syncThemeChrome();
  updateSettingsControls();
}

function updateSettingsControls() {
  const theme = $("[data-setting=theme]");
  theme.value = settings.theme;
  $("[data-theme-note]").textContent = THEME_NOTES[settings.theme] || THEME_NOTES.auto;
  $(`[name=answers][value=${settings.hideAnswers ? "inline" : "column"}]`).checked = true;
  $("[data-setting=type-on-open]").checked = typeOnOpen();
  $("#summary-settings").textContent =
    `${theme.selectedOptions[0].text} · ${settings.hideAnswers ? "Inline answers" : "Answers in a column"}`;

  const lock = $("[data-setting=lock-minutes]");
  const minutes = settings.lockMinutes ?? 5;
  lock.value = String(minutes);
  if (!lock.value) lock.add(new Option(`${minutes} minutes`, String(minutes), false, true));
  $("#summary-privacy").textContent = minutes
    ? `Lock again after ${lock.selectedOptions[0].text}` : "No idle timer";
  const time = `${10 + Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, "0")}`;
  $("[data-lock-example]").textContent = minutes
    ? `Example: Last activity at 10:00. Locks again at ${time}.`
    : "With Never selected, inactivity won’t lock your pages. Use Lock now when you’re done.";
}

let output = null;

function answersInline(id) {
  const layout = store.get("answers:" + id);
  return layout === "inline" || (layout !== "column" && settings.hideAnswers);
}

function applyAnswerLayout() {
  document.body.classList.toggle("answers-inline", answersInline(state.active));
  if (output) el.pagePreviewBody.classList.toggle("answers-inline", answersInline(output.id));
}

const settingsRail = $(".settings-rail");
const settingsNav = $(".settings-tabs");
const settingsBack = $("[data-settings-back]");
const settingsTabs = $$("[data-settings-tab]");
const settingsPanels = $$("[data-settings-panel]");
let lastSection = "settings";

for (const version of $$("[data-settings-version]")) version.textContent = `v${APP_VERSION}`;
$("#summary-updates").textContent = `Omacus v${APP_VERSION}`;

function compactSettings() {
  return getComputedStyle($(".settings-card")).getPropertyValue("--compact").trim() === "1";
}

function showSettingsTab(name, resizing = false) {
  if (name === "updates") describeUpdate();
  const compact = compactSettings();
  const index = compact && !name;
  if (name) lastSection = name;
  const current = settingsTabs.find(button => button.dataset.settingsTab === lastSection);
  settingsRail.hidden = compact && !index;
  settingsBack.hidden = !compact || index;
  $("#settings-title").textContent = index ? "Settings" : $(`#section-${lastSection}`).textContent;
  if (!resizing) $("[data-reset-confirmation]").hidden = true;
  settingsNav.setAttribute("role", compact ? "navigation" : "tablist");
  if (compact) settingsNav.removeAttribute("aria-orientation");
  else settingsNav.setAttribute("aria-orientation", "vertical");
  for (const button of settingsTabs) {
    if (compact) {
      button.removeAttribute("role");
      button.removeAttribute("aria-selected");
      button.tabIndex = 0;
    } else {
      button.setAttribute("role", "tab");
      button.setAttribute("aria-selected", String(button === current));
      button.tabIndex = button === current ? 0 : -1;
    }
  }
  for (const panel of settingsPanels) {
    panel.hidden = index || panel.dataset.settingsPanel !== lastSection;
    panel.setAttribute("role", compact ? "region" : "tabpanel");
    panel.setAttribute("aria-labelledby", "settings-title");
    if (!panel.hidden && !resizing) panel.scrollTop = 0;
  }
  if (resizing && document.activeElement.closest("[data-settings-panel]")) return;
  (settingsBack.hidden ? current : settingsBack).focus();
}

function backFromSync() {
  const back = $("#panel-sync:not([hidden]) :is(.sync-back, [data-sync-cancel])");
  if (!back) return false;
  back.click();
  return true;
}

settingsBack.addEventListener("click", () => {
  if (!backFromSync()) showSettingsTab();
});
$("[data-show-updates]").addEventListener("click", () => showSettingsTab("updates"));
settingsNav.addEventListener("keydown", event => {
  const buttons = settingsTabs.filter(button => !button.hidden);
  const at = buttons.indexOf(event.target);
  const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[event.key];
  if (next == null || at < 0) return;
  event.preventDefault();
  const button = buttons[(next + buttons.length) % buttons.length];
  if (compactSettings()) button.focus();
  else showSettingsTab(button.dataset.settingsTab);
});

new ResizeObserver(() => {
  if (el.settings.hidden) return;
  if (compactSettings() !== (settingsNav.getAttribute("role") === "navigation")) showSettingsTab(lastSection, true);
  if (document.activeElement.closest("[data-settings-panel]")) document.activeElement.scrollIntoView({ block: "nearest" });
}).observe(el.settings);

const shortcutRows = $$(".shortcut-list div");
if (/Mac|iPad|iPhone/.test(navigator.platform)) {
  for (const key of $$(".shortcut-list dt")) key.textContent = key.textContent.replace("Ctrl", "Cmd");
}
$("[data-shortcut-search]").addEventListener("input", event => {
  const query = event.target.value.toLowerCase().replace(/\s/g, "");
  for (const row of shortcutRows) row.hidden = !row.textContent.toLowerCase().replace(/\s/g, "").includes(query);
  $("[data-no-shortcuts]").hidden = shortcutRows.some(row => !row.hidden);
});

function showBuildHash() {
  const node = $("[data-build-hash]");
  if (!node) return;
  const hash = (document.querySelector('meta[name="omacus-build"]')?.content || "").trim();
  node.textContent = /^[0-9a-f]{64}$/i.test(hash) ? hash : "Not a published build.";
}

let settingsOpener = null;

const SETTINGS_FOCUSABLE = 'summary, a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function settingsFocusable(root) {
  if (!root) return [];
  return [...root.querySelectorAll(SETTINGS_FOCUSABLE)].filter((node) => {
    if (!node.getClientRects().length || node.matches("input[type=radio]:not(:checked)")) return false;
    // The backdrop stays clickable, and it is not a tab stop.
    return node.getAttribute("tabindex") !== "-1";
  });
}

function nestedDialogOpen() {
  return [el.switcher, el.lock, el.syncMove, el.item, el.handleDialog, el.pick, el.confirm, el.rowMenu]
    .some((node) => node && !node.hidden);
}

function focusSettingsDialog() {
  let frames = 0;
  const place = () => {
    if (!el.settings || el.settings.hidden) return;
    const card = el.settings.querySelector(".settings-card");
    if (!card) return;
    const active = document.activeElement;
    if (active && card.contains(active)) return;
    // Un-hiding and focusing in one turn is not enough for WebKit. A layout
    // read makes the card focusable, and a few frames cover a click that
    // puts focus back on the button that opened Settings.
    void card.getBoundingClientRect();
    const items = settingsFocusable(card);
    if (items[0]) items[0].focus();
    if (!card.contains(document.activeElement)) {
      if (card.tabIndex < 0) card.tabIndex = -1;
      card.focus();
    }
    frames += 1;
    if (frames < 12 && !card.contains(document.activeElement)) requestAnimationFrame(place);
  };
  place();
}

function openSettings(tab) {
  closeMenu();
  if (!el.settings) return;
  const opening = el.settings.hidden;
  if (opening) {
    settingsOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    lastSection = "settings";
  }
  updateSettingsControls();
  showBuildHash();
  el.settings.hidden = false;
  showSettingsTab(tab);
  if (opening) focusSettingsDialog();
}

function closeSettings() {
  if (!el.settings || el.settings.hidden) return;
  el.settings.hidden = true;
  $("[data-reset-confirmation]", el.settings).hidden = true;
  const back = settingsOpener;
  settingsOpener = null;
  if (back && back === view?.contentDOM) {
    view.focus();
    const { anchor, head } = view.state.selection.main;
    const start = view.domAtPos(anchor);
    const end = view.domAtPos(head);
    document.getSelection()?.setBaseAndExtent(start.node, start.offset, end.node, end.offset);
  } else if (back && document.contains(back)) back.focus({ preventScroll: true });
}

addEventListener("focusin", () => {
  if (!el.settings || el.settings.hidden || nestedDialogOpen()) return;
  const card = el.settings.querySelector(".settings-card");
  if (!card || card.contains(document.activeElement)) return;
  const items = settingsFocusable(card);
  if (items[0]) items[0].focus();
}, true);

addEventListener("keydown", (event) => {
  if (event.key !== "Tab" || !el.settings || el.settings.hidden || nestedDialogOpen()) return;
  const card = el.settings.querySelector(".settings-card");
  const items = settingsFocusable(card);
  if (!items.length) return;
  const first = items[0];
  const last = items[items.length - 1];
  const active = document.activeElement;
  const inside = !!(card && card.contains(active));
  if (event.shiftKey && (!inside || active === first)) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && (!inside || active === last)) {
    event.preventDefault();
    first.focus();
  }
}, true);

function toggleAnswers() {
  const key = "answers:" + state.active;
  const current = store.get(key);
  if (el.settings.hidden && (current === "column" || current === "inline")) {
    store.set(key, current === "inline" ? "column" : "inline");
    applyAnswerLayout();
    toast(current === "column" ? "Answers sit after each line on this page." : "Answers are in the column on this page.");
    return;
  }
  settings.hideAnswers = !settings.hideAnswers;
  saveSettings();
  applySettings();
  toast(settings.hideAnswers ? "Answers sit after each line by default." : "Answers are in the column by default.");
}

applySettings();
matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
  if (settings.theme === "auto") applySettings();
});
$("[data-setting=theme]")?.addEventListener("change", (e) => {
  settings.theme = e.target.value;
  saveSettings();
  applySettings();
});
$(".answer-choice").addEventListener("change", (e) => {
  settings.hideAnswers = e.target.value === "inline";
  saveSettings();
  applySettings();
});
$("[data-setting=type-on-open]")?.addEventListener("change", (e) => {
  settings.typeOnOpen = e.target.checked;
  saveSettings();
});
$("[data-setting=lock-minutes]")?.addEventListener("change", (e) => {
  const minutes = Number(e.target.value);
  settings.lockMinutes = Number.isFinite(minutes) ? Math.max(0, Math.min(240, minutes)) : 5;
  saveSettings();
  updateSettingsControls();
  noteActivity();
});

// Older builds stored each page under `sheet:`. Read those once and write `page:`.
function migratePageKeys() {
  for (const key of storeKeys()) {
    if (!key.startsWith("sheet:")) continue;
    const id = key.slice("sheet:".length);
    if (store.get("page:" + id) == null) {
      const value = store.get(key);
      if (value != null) store.set("page:" + id, value);
    }
    store.remove(key);
  }
}

function storedPage(id) {
  return typeof id === "string" && !!id && store.get("page:" + id) !== null;
}

function load() {
  migratePageKeys();
  let index = {};
  try {
    index = JSON.parse(store.get("index") ?? "{}");
  } catch {}
  const order = Array.isArray(index.order) ? index.order.filter((id) => storedPage(id)) : [];
  const fromTree = pageIds(index.tree).filter((id) => storedPage(id));
  const known = [...new Set([...order, ...fromTree])];
  state.texts = new Map(known.map((id) => [id, store.get("page:" + id)]));
  if (Array.isArray(index.tree)) {
    state.tree = sanitize(index.tree, new Set(known));
    appendMissing(state.tree, order);
    appendMissing(state.tree, known);
  } else {
    state.tree = fromPages(order);
  }
  syncOrder();
  state.active = state.order.includes(index.active) ? index.active : state.order[0] ?? null;
  librarySeeded = index.seeded === true;
  state.handles = new Map();
  const saved = index.handles && typeof index.handles === "object" ? index.handles : {};
  for (const [id, handle] of Object.entries(saved)) {
    if (typeof handle === "string" && handle) state.handles.set(id, handle);
  }
  ensureHandles();
}

function syncOrder() {
  state.order = pageIds(state.tree);
}

let librarySeeded = false;

// The folders, the order, and the short names as sync last heard of them.
let indexNoted = null;

function saveIndex(notify = true) {
  syncOrder();
  const saved = store.set("index", JSON.stringify({
    order: state.order,
    active: state.active,
    tree: state.tree,
    handles: Object.fromEntries(state.handles),
    seeded: librarySeeded,
  }));
  // A new folder, a move, or a rename changes no page text, so nothing told
  // sync about it. It only left this device with the next line typed.
  const shape = JSON.stringify([state.tree, [...state.handles]]);
  if (shape === indexNoted) return saved;
  const first = indexNoted === null;
  indexNoted = shape;
  // The copy sync is installing is not this device's own change.
  if (notify && !first && !applyingRemote) noteSyncEdit();
  return saved;
}

function installLibrary(lib) {
  state.texts = new Map(Object.entries(lib.texts));
  state.tree = lib.tree;
  state.handles = new Map(Object.entries(lib.handles));
  state.active = lib.active;
  librarySeeded = true;
  syncOrder();
  for (const [id, text] of state.texts) store.set("page:" + id, text);
  saveIndex();
}

let syncTouched = () => {};
let syncDeleted = () => {};
let syncRestored = () => {};
let applyingRemote = false;
let syncPlaces = null;
const sideCollapsed = { vault: false, local: false };
let sidePick = new Set();
let sideAnchor = "";
let pendingMove = null;

// A view over the existing synced/local membership; switching never moves a page.
let sideScope = ["all", "vault", "local"].includes(store.get("side-scope")) ? store.get("side-scope") : "all";
const sideSearch = document.querySelector("[data-side-search]");
const vaultSwitch = document.querySelector("[data-vault-switch]");
const vaultMenu = document.querySelector("[data-vault-menu]");
const createMenu = document.querySelector("[data-side-create]");
const createToggle = document.querySelector("[data-side-create-toggle]");

let pagesReady = false;
function setPagesReady(ready) {
  pagesReady = ready;
  const actions = $$('[data-action="new"], [data-action="new-folder"], [data-action="import"], [data-action="export"], [data-action="ask-reset"]');
  for (const control of [createToggle, el.menuButton, el.importInput, ...actions]) control.disabled = !ready;
  el.sheets.inert = el.deleted.inert = !ready;
}

function closeSideMenus(focus = false) {
  const trigger = !vaultMenu.hidden ? vaultSwitch : !createMenu.hidden ? createToggle : null;
  vaultMenu.hidden = createMenu.hidden = true;
  vaultSwitch.setAttribute("aria-expanded", "false");
  createToggle.setAttribute("aria-expanded", "false");
  if (focus) trigger?.focus();
}
function chooseSideScope(scope) {
  sideScope = scope;
  store.set("side-scope", scope);
  sidePick.clear();
  sideAnchor = "";
  sideSearch.value = "";
  closeSideMenus(true);
  renderSidebar();
}
function renderCreateChoices() {
  createMenu.replaceChildren();
  const destinations = syncPlaces && sideScope === "all"
    ? [["vault", "New page in " + (syncPlaces.vaultName || "My pages")], ["local", "New page on this device"]]
    : [[sideScope, "New page"]];
  for (const [scope, label] of destinations) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.dataset.createDestination = scope;
    button.addEventListener("click", () => {
      if (syncPlaces) chooseSideScope(scope);
      action("new");
    });
    createMenu.append(button);
  }
  if (!syncPlaces || sideScope !== "local") {
    const folder = document.createElement("button");
    folder.type = "button";
    folder.dataset.action = "new-folder";
    folder.textContent = syncPlaces && sideScope === "all" ? "New folder in " + (syncPlaces.vaultName || "My pages") : "New folder";
    createMenu.append(folder);
  }
}
let shownVault;
function renderVaultChoices() {
  const name = syncPlaces?.vaultName || "My pages";
  const key = JSON.stringify([!!syncPlaces, sideScope, name]);
  if (shownVault === key) return;
  shownVault = key;
  const choices = syncPlaces
    ? [["all", "All pages", "Across your vaults"], ["vault", name, "Synced across devices"], ["local", "On this device", "Local only"]]
    : [["local", "On this device", "Local only"]];
  const active = syncPlaces ? sideScope : "local";
  document.querySelector("[data-vault-label]").textContent = choices.find(([id]) => id === active)[1];
  sideSearch.placeholder = active === "all" ? "Find across vaults…" : "Find a page…";
  const rows = choices.map(([id, label, detail]) => {
    const button = document.createElement("button");
    button.type = "button";
    button.dataset.vaultScope = id;
    button.setAttribute("aria-pressed", String(active === id));
    const text = document.createElement("span");
    text.textContent = label;
    const sub = document.createElement("small");
    sub.textContent = detail;
    text.append(sub);
    button.append(text);
    if (active === id) {
      const check = svgEl("svg", { viewBox: "0 0 24 24", "aria-hidden": "true" });
      check.append(svgEl("path", { d: "m5 12 4 4L19 6" }));
      button.append(check);
    }
    button.addEventListener("click", () => chooseSideScope(id));
    return button;
  });
  document.querySelector("[data-vault-choices]").replaceChildren(...rows);
}
vaultSwitch.addEventListener("click", () => {
  const open = vaultMenu.hidden;
  closeSideMenus();
  vaultMenu.hidden = !open;
  vaultSwitch.setAttribute("aria-expanded", String(open));
  if (open) vaultMenu.querySelector("button")?.focus();
});
createToggle.addEventListener("click", () => {
  const open = createMenu.hidden;
  closeSideMenus();
  createMenu.hidden = !open;
  createToggle.setAttribute("aria-expanded", String(open));
  if (open) { renderCreateChoices(); createMenu.querySelector("button")?.focus(); }
});
sideSearch.addEventListener("input", renderSidebar);
sideSearch.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  event.preventDefault();
  event.stopPropagation();
  sideSearch.value = "";
  vaultSwitch.focus();
  renderSidebar();
});
document.addEventListener("click", (event) => {
  if (!event.target.closest(".side-head, .side-search-tools")) closeSideMenus();
});
for (const menu of [vaultMenu, createMenu]) menu.addEventListener("keydown", (event) => {
  if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); closeSideMenus(true); }
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
  const buttons = [...menu.querySelectorAll("button")].filter(b => b.getClientRects().length);
  const index = buttons.indexOf(document.activeElement);
  const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 : (index + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
  event.preventDefault();
  buttons[next]?.focus();
});
function scopedTrash() {
  return loadTrash().filter(item => !syncPlaces || sideScope === "all" || syncSectionOf(item.id) === sideScope);
}

function setSyncPlaces(places) {
  syncPlaces = places || null;
  if (!syncPlaces) sidePick.clear();
  renderSidebar({ keepPlace: true });
}

if (document.documentElement.dataset.syncTest === "1") {
  globalThis.omacusShowPlaces = setSyncPlaces;
  globalThis.omacusDemoLibrary = () => {
    globalThis.omacusBlankLibrary();
    const folder = createFolder(state.tree, null, "pantry");
    renameFolder(state.tree, folder, "Pantry");
    const pages = ["Cake\nslice 1", "Bread\nloaf 1", "Ferry\npier 2", "Oats\nbowl 2"];
    for (const text of pages) addSheet(text, { select: false, parent: folder });
    state.active = state.order[0] ?? null;
    saveTrash([{ id: "kept", text: "Kept\nold loaf", at: 1 }]);
    saveIndex();
    renderSidebar();
    renderDeleted();
    if (state.active) showSheet();
  };
  globalThis.omacusBlankLibrary = () => {
    state.texts = new Map();
    state.tree = [];
    state.handles = new Map();
    state.order = [];
    state.active = null;
    docBytes = new Uint8Array();
    librarySeeded = true;
    globalThis.__omacusBlank = true;
    for (const key of storeKeys()) {
      if (key.startsWith("page:") || key.startsWith("sheet:") || key === "library-doc") store.remove(key);
    }
    saveTrash(loadTrash().filter(item => !gone.includes(item.id)));
    saveIndex();
    renderSidebar();
  };
  globalThis.omacusPageText = (id) => state.texts.get(id) ?? null;
  globalThis.omacusReplacePage = (id, text) => {
    if (!id || !state.texts.has(id)) return false;
    state.texts.set(id, text);
    if (state.active === id) showSheet();
    saveSheet(id);
    renderSidebar();
    return true;
  };
}

function sideCaption(text, kind, count) {
  const row = document.createElement("div");
  row.className = "side-sync-label";
  row.dataset.syncSection = kind;
  row.dataset.dropSection = kind;
  const open = !sideCollapsed[kind];
  const button = document.createElement("button");
  button.type = "button";
  button.className = "side-section";
  button.setAttribute("aria-expanded", String(open));
  button.setAttribute("aria-label", `${open ? "Collapse" : "Expand"} ${text}`);
  const mark = document.createElement("span");
  mark.className = "chevron";
  mark.append(chevronIcon());
  const label = document.createElement("span");
  label.textContent = `${text} · ${count}`;
  button.append(mark, label);
  row.append(button);
  if (kind === "local" && count === 0) {
    const hint = document.createElement("p");
    hint.className = "side-sync-hint";
    hint.textContent = `Pages you move here stay on ${herePhrase()}.`;
    row.append(hint);
  }
  button.addEventListener("click", (event) => {
    event.preventDefault();
    event.stopPropagation();
    sideCollapsed[kind] = !sideCollapsed[kind];
    renderSidebar();
  });
  return row;
}

function sidePickNote() {
  const row = document.createElement("div");
  row.className = "side-sync-label";
  const button = document.createElement("button");
  button.type = "button";
  button.className = "side-section";
  button.textContent = sidePick.size === 1 ? "1 selected · Clear" : `${sidePick.size} selected · Clear`;
  button.addEventListener("click", (event) => {
    event.preventDefault();
    event.stopPropagation();
    sidePick.clear();
    renderSidebar();
  });
  row.append(button);
  return row;
}

function syncSectionOf(id) {
  if (!syncPlaces) return null;
  return (syncPlaces.localIds || []).includes(id) ? "local" : "vault";
}

function herePhrase() {
  const raw = String(syncPlaces?.here || "On this computer").replace(/^On\s+/i, "");
  const place = raw.replace(/^(this\s+)+/i, "");
  return `this ${place}`.replace(/\s+/g, " ").trim();
}

function closeSyncMove() {
  if (el.syncMove) el.syncMove.hidden = true;
  pendingMove = null;
}

function syncDestinations() {
  if (!syncPlaces) return [];
  return [
    { id: "vault", label: syncPlaces.vaultName || "My pages" },
    { id: "local", label: syncPlaces.here || "On this computer" },
  ];
}

function askSyncMove(ids, inVault) {
  const destination = inVault ? "vault" : "local";
  const unique = [...new Set(ids)].filter(id => state.order.includes(id) && syncSectionOf(id) !== destination);
  if (!unique.length || !syncPlaces || !el.syncMove) return;
  if (unique.some(id => coveringLock(state.tree, id))) return toast("This move could change folder password protection.");
  const name = syncPlaces.vaultName || "My pages";
  const place = herePhrase();
  const many = unique.length > 1;
  pendingMove = { ids: unique, inVault, source: unique.map(stamp) };
  if (inVault) {
    el.syncMoveTitle.textContent = many
      ? `Move ${unique.length} pages into ${name}?`
      : `Move “${pageLabel(unique[0])}” into ${name}?`;
    el.syncMoveDetail.textContent = many
      ? `They join ${name}. Other phones and computers get these copies. If they already have one, it stays one page. Nothing is deleted. You can move them back.`
      : `It joins ${name}. Other phones and computers get this copy. If they already have it, it stays one page. Nothing is deleted. You can move it back.`;
  } else {
    el.syncMoveTitle.textContent = many
      ? `Move ${unique.length} pages out of ${name}?`
      : `Move “${pageLabel(unique[0])}” out of ${name}?`;
    el.syncMoveDetail.textContent = many
      ? `They stay on ${place}. Other phones and computers take them out of ${name}. The copy already there stays there and will not get later changes. Nothing is deleted. You can move them back.`
      : `It stays on ${place}. Other phones and computers take it out of ${name}. The copy already there stays there and will not get later changes. Nothing is deleted. You can move it back.`;
  }
  el.syncMove.hidden = false;
  $("[data-sync-move-yes]")?.focus();
}

function commitSyncMove() {
  if (!pendingMove || typeof syncPlaces?.move !== "function") {
    closeSyncMove();
    return;
  }
  const { ids, inVault, source } = pendingMove;
  closeSyncMove();
  if (ids.some((id, i) => stamp(id) !== source[i] || coveringLock(state.tree, id))) return toast(changedItem);
  syncPlaces.move(ids, inVault);
  sidePick.clear();
  const where = inVault ? (syncPlaces.vaultName || "My pages") : (syncPlaces.here || "On this computer");
  const message = ids.length === 1
    ? `Moved ${pageLabel(ids[0])} to ${where}.`
    : `Moved ${ids.length} pages to ${where}.`;
  toast(message, {
    label: "Undo",
    run() {
      if (!syncPlaces?.move || ids.some(id => !state.order.includes(id) || coveringLock(state.tree, id) ||
        syncSectionOf(id) !== (inVault ? "vault" : "local"))) return toast("The pages changed. Nothing was undone.");
      syncPlaces.move(ids, !inVault);
    },
  }, 10000);
  renderSidebar();
}
// A save that lands while a synced copy is being installed is told to sync
// once the install is done, so the edit does not wait for the next poll.
let editDuringRemote = false;

function noteSyncEdit() {
  if (applyingRemote) editDuringRemote = true;
  else syncTouched();
}

const pageWrites = new Map();
let refreshPageStatus;

function syncPageStatus() {
  const id = state.active;
  const write = pageWrites.get(id);
  return { id, pending: pendingSave?.id === id || write?.pending, saved: write?.saved };
}

function saveSheet(id) {
  if (id === "shared" || !id || !state.texts.has(id)) return Promise.resolve(false);
  const merged = mergeTabPage(id);
  const saved = store.set("page:" + id, state.texts.get(id));
  const write = { pending: true };
  pageWrites.set(id, write);
  saved.then(ok => {
    write.pending = false;
    write.saved = ok ? Date.now() : false;
    if (state.active === id && pageWrites.get(id) === write) refreshPageStatus?.();
  });
  const noted = noteDocPage(id, merged);
  noteSyncEdit();
  return Promise.all([saved, noted]).then(([ok]) => ok);
}

// The library document is the source of truth. Pages stay in IndexedDB either way,
// and a failed backup leaves them there without a document.
let docBytes = null;
let docSaved = "";
let docHeld = false;
let docPromise = null;

function bytesToB64(bytes) {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

function sameBytes(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

// This device opened the pages. Written into the sealed library at most every
// ten minutes, so the other devices can tell one in use from one left in a drawer.
function noteDeviceOpened(id, seconds) {
  if (!id || !docBytes || !docBytes.length || docHeld) return false;
  let next;
  try {
    next = docNoteSeen(docBytes, id, seconds, 600);
  } catch {
    return false;
  }
  if (!next || !next.length || sameBytes(next, docBytes)) return false;
  docBytes = next;
  docSaved = bytesToB64(next);
  Promise.resolve(store.set("library-doc", docSaved)).catch(() => {});
  return true;
}

// When each device last opened the pages: id to seconds since 1970.
function devicesOpened() {
  try {
    const shown = JSON.parse(docState(docBytes) || "{}");
    return shown && typeof shown.seen === "object" && shown.seen ? shown.seen : {};
  } catch {
    return {};
  }
}

function b64ToBytes(text) {
  const binary = atob(text);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

function folderSeeds() {
  const out = [];
  const walk = (list, parent) => {
    for (const node of list ?? []) {
      if (node?.type !== "folder") continue;
      const row = { id: node.id, name: node.name || "" };
      if (parent) row.parent = parent;
      out.push(row);
      walk(node.children, node.id);
    }
  };
  walk(state.tree, null);
  return out;
}

function libraryPages() {
  const pages = [];
  for (const id of state.order) {
    if (!id || id === "shared") continue;
    pages.push({ id, text: state.texts.get(id) ?? "" });
  }
  return pages;
}

function ensureLibraryDoc() {
  if (docPromise) return docPromise;
  docPromise = ensureLibraryDocOnce();
  return docPromise;
}

async function ensureLibraryDocOnce() {
  if (EMBED || docHeld || !engineReady) return null;
  const existing = store.get("library-doc");
  if (existing) {
    try {
      docBytes = b64ToBytes(existing);
      docSaved = existing;
      showDocConflicts();
      return docBytes;
    } catch {
      docHeld = true;
      docBytes = null;
      return null;
    }
  }
  const version = document.querySelector('meta[name="omacus-version"]')?.content || "";
  let index = {};
  try {
    index = JSON.parse(store.get("index") || "{}");
  } catch {
    index = {};
  }
  const pages = libraryPages();
  let zip;
  try {
    zip = zipBytes(backupEntries({
      version,
      library: index,
      settings,
      trash: loadTrash(),
      pages,
    }));
  } catch {
    docHeld = true;
    return null;
  }
  const backup = bytesToB64(zip);
  if (!store.get("sync-backup")) {
    try {
      await store.set("sync-backup", backup);
    } catch {
      docHeld = true;
      return null;
    }
    if (store.get("sync-backup") !== backup) {
      docHeld = true;
      return null;
    }
  }
  try {
    docBytes = docMigrate(JSON.stringify({ pages, folders: folderSeeds() }));
  } catch {
    docHeld = true;
    docBytes = null;
    return null;
  }
  const encoded = bytesToB64(docBytes);
  try {
    await store.set("library-doc", encoded);
  } catch {
    docHeld = true;
    docBytes = null;
    return null;
  }
  docSaved = encoded;
  return docBytes;
}

let pendingConflicts = [];
let deferredPick = false;
let pickOpener;
let picking = false;
const pickBoth = $("[data-pick-both]");
const review = $("[data-review]");

function refreshPendingNotice() {
  const here = pendingConflicts.some(row => row.page_id === state.active);
  el.editor.inert = here || !!output;
  $("[data-pending]").hidden = !pendingConflicts.length || !el.pick.hidden;
  $("[data-pending-note]").textContent = here
    ? "This page has two versions. Review them before editing."
    : "Changes are waiting for a decision.";
}

function deferPick() {
  if (picking) return;
  deferredPick = true;
  el.pick.hidden = true;
  refreshPendingNotice();
  if (pickOpener?.isConnected && pickOpener !== document.body) pickOpener.focus({ preventScroll: true });
  if (document.activeElement === document.body || el.pick.contains(document.activeElement)) review.focus();
}

review.addEventListener("click", () => {
  deferredPick = false;
  showDocConflicts();
});
$("[data-pick-later]").addEventListener("click", deferPick);
pickBoth.addEventListener("click", () => choosePick(false, true));

function showDocConflicts() {
  if (!docBytes || !el.pick) return;
  try {
    pendingConflicts = JSON.parse(docConflicts(docBytes) || "[]");
  } catch {
    return;
  }
  if (!pendingConflicts.length) {
    deferredPick = false;
    el.pick.hidden = true;
  } else if (!deferredPick && !picking && (!el.pick.hidden || (!pageDecision() && !nestedDialogOpen() && el.settings.hidden))) {
    openPick(pendingConflicts[0]);
  }
  refreshPendingNotice();
}

function openPick(conflict) {
  const page = conflict.page_id;
  const sealed = conflict.line_id === "body" || isLock(conflict.ours) || isLock(conflict.theirs) || pageConcealed(page);
  if (el.pick.hidden) pickOpener = document.activeElement;
  closeMenu();
  el.pick.dataset.page = page;
  el.pick.dataset.line = conflict.line_id;
  el.pickTitle.textContent = `Resolve changes · ${sealed ? LOCKED_PAGE : pageLabel(page)}`;
  el.pickDetail.textContent = sealed ? "This locked page changed in two places. Its contents stay hidden." : pageContext(page);
  el.pickLines.hidden = sealed;
  el.pickOurs.textContent = sealed ? "" : conflict.ours || "Blank line";
  el.pickTheirs.textContent = sealed ? "" : conflict.theirs || "Blank line";
  $("[data-pick-before]").textContent = "";
  $("[data-pick-after]").textContent = "";
  $("[data-pick-impact]").textContent = "";
  pickBoth.hidden = true;
  if (!sealed) {
    const ours = shownPlain(page).split("\n");
    const at = ours.indexOf(conflict.ours);
    if (at >= 0 && at === ours.lastIndexOf(conflict.ours)) {
      const other = ours.slice();
      other[at] = conflict.theirs;
      el.pickDetail.textContent += ` · Line ${at + 1} changed in two places.`;
      $("[data-pick-before]").textContent = ours[at - 1] || "";
      $("[data-pick-after]").textContent = ours[at + 1] || "";
      const answers = lines => {
        const text = lines.join("\n");
        const pages = text.includes("@") ? pageCatalog(page) : null;
        const source = pages?.find(row => row.id === page);
        if (source) source.text = text;
        return JSON.parse(pageLayout({ sheet: page, handle: state.handles.get(page) || "", text, pages }));
      };
      const current = answers(ours);
      const alternative = answers(other);
      for (let i = current.length - 1; i >= at; i--) {
        const a = current[i]?.display;
        const b = alternative[i]?.display;
        if (!a || !b || a === b) continue;
        $("[data-pick-impact]").textContent = `Using the other line changes the answer on line ${i + 1} from ${a} to ${b}.`;
        break;
      }
    }
    pickBoth.hidden = at < 0 || pendingConflicts.filter(row => row.page_id === page).length !== 1
      || !!coveringLock(state.tree, page) || isLock(state.texts.get(page));
  }
  $("[data-pick-consequence]").textContent = (sealed
    ? "Choosing a copy replaces the other one."
    : "Choosing a line replaces the other one and recalculates the page.")
    + (pickBoth.hidden ? "" : " Keep both leaves the current line here and saves the alternative as a separate page.")
    + " Decide later keeps both changes pending.";
  el.pickKeep.textContent = sealed ? "Keep this copy" : "Keep this line";
  el.pickOther.textContent = sealed ? "Use the other copy" : "Use the other line";
  el.pick.hidden = false;
  $("[data-pick-later]").focus({ preventScroll: true });
  el.pick.scrollTop = 0;
}

function mergeTabPage(id) {
  if (!docBytes || docHeld) return;
  const stored = store.get("library-doc");
  if (!stored || stored === docSaved) return;
  const text = state.texts.get(id);
  try {
    const ancestor = docSnapshot(docBytes, id);
    let bytes = docUnion(docBytes, b64ToBytes(stored));
    const disk = docSnapshot(bytes, id);
    if (disk === ancestor) return docApply(bytes, id, text);
    // The lines already stored are the last common copy. Diff against that,
    // then fold this editor and the other copy.
    bytes = docApply(bytes, id, ancestor);
    bytes = docMergeDisk(bytes, id, text, disk);
    const merged = docSnapshot(bytes, id);
    if (merged !== text && !isLock(text) && !isLock(disk)) {
      state.texts.set(id, merged);
      if (id === state.active) patchOpenEditor();
    }
    return bytes;
  } catch {
    return null;
  }
}

async function noteDocPage(id, merged) {
  if (EMBED || docHeld || !engineReady || merged === null) return;
  if (!docBytes) {
    const made = await ensureLibraryDoc();
    if (!made) return;
  }
  const text = state.texts.get(id) ?? "";
  let bytes = merged || docBytes;
  try {
    if (!merged && docSnapshot(bytes, id) !== text) bytes = docApply(bytes, id, text);
    bytes = docSetFolders(bytes, JSON.stringify(folderSeeds()));
  } catch {
    return;
  }
  docBytes = bytes;
  const encoded = bytesToB64(bytes);
  docSaved = encoded;
  await store.set("library-doc", encoded);
  showDocConflicts();
}

async function dropDocPage(id) {
  if (EMBED || docHeld || !docBytes || !id || id === "shared") return;
  try {
    docBytes = docRemove(docBytes, id);
  } catch {
    return;
  }
  const encoded = bytesToB64(docBytes);
  docSaved = encoded;
  await store.set("library-doc", encoded);
}

async function choosePick(theirs, both = false) {
  const page = el.pick?.dataset.page;
  const line = el.pick?.dataset.line;
  if (picking || el.pick.hidden || !docBytes || !page || !line) return;
  picking = true;
  try {
    if (applyingRemote || pendingSave?.id === page || store.get("library-doc") !== docSaved
        || docSnapshot(docBytes, page) !== state.texts.get(page)) throw new Error();
    if (both) {
      if (pickBoth.hidden || pageConcealed(page) || coveringLock(state.tree, page)) return;
      const other = docSnapshot(docPick(docBytes, page, line, true), page);
      const copy = addSheet(other, { select: false, parent: folderOf(state.tree, page), destination: syncSectionOf(page) });
      if (!copy) return;
      const saved = docBytes;
      await storeDrained();
      if (docBytes !== saved || store.get("library-doc") !== docSaved || store.get("page:" + copy) !== other) throw new Error();
    }
    const next = docPick(docBytes, page, line, theirs);
    const remaining = JSON.parse(docConflicts(next));
    if (remaining.some(row => row.page_id === page && row.line_id === line)) throw new Error();
    const snapshot = docSnapshot(next, page);
    docBytes = next;
    state.texts.set(page, snapshot);
    if (isLock(snapshot) || line === "body") forgetPage(page);
    if (state.active === page) refreshOpenEditor();
    else refreshLinkedAnswers();
    const saved = await saveSheet(page);
    if (!saved) toast("Couldn’t save the page. Keep this tab open.");
    el.pick.hidden = true;
    renderSidebar({ keepPlace: true });
  } catch {
    toast("Couldn’t apply that choice. Review the latest changes before trying again.");
  } finally {
    picking = false;
    showDocConflicts();
    if (el.pick.hidden) {
      if (pickOpener?.isConnected && pickOpener !== review) pickOpener.focus({ preventScroll: true });
      if (document.activeElement === document.body && !pageConcealed(state.active)) focusOpenedPage();
    }
  }
}

function newId() {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 6);
}

function addSheet(text, { select = true, parent, destination } = {}) {
  let folder = parent;
  if (parent === undefined) {
    folder = state.active && state.active !== "shared" ? folderOf(state.tree, state.active) : null;
  }
  const cover = folder ? coveringLock(state.tree, folder) : null;
  if (cover && !folderKeys.has(cover.id) && !isLock(text)) {
    pendingNew = { parent: folder, text };
    openLock("unlock-folder", cover.id);
    toast("Unlock the folder before adding a page.");
    return null;
  }
  const id = newId();
  let stored = text;
  if (cover && folderKeys.has(cover.id) && !isLock(text)) {
    const sealed = sealWith(folderKeys.get(cover.id), cover.lock, text, id);
    if (!sealed) {
      toast("That lock could not be read.");
      return null;
    }
    stored = sealed;
    plains.set(id, text);
  }
  if (syncPlaces && destination) syncPlaces.move([id], destination === "vault");
  state.texts.set(id, stored);
  if (!insertNode(state.tree, folder, 0, { type: "page", id })) state.tree.unshift({ type: "page", id });
  syncOrder();
  const taken = new Set([...state.handles.values()].map((h) => h.toLowerCase()));
  state.handles.set(id, allocateHandle(heading(text), taken));
  saveSheet(id);
  if (select) {
    state.active = id;
    expandTo(state.tree, id);
  }
  saveIndex();
  return id;
}

// Existing pages keep the handle already stored. A title change does not allocate again.
function ensureHandles() {
  const taken = new Set([...state.handles.values()].map((h) => h.toLowerCase()));
  let dirty = false;
  const assign = (id, title) => {
    if (state.handles.has(id)) return;
    const handle = allocateHandle(title, taken);
    state.handles.set(id, handle);
    taken.add(handle.toLowerCase());
    dirty = true;
  };
  for (const id of state.order) assign(id, heading(state.texts.get(id) || ""));
  for (const item of loadTrash()) {
    if (item.handle && !state.handles.has(item.id)) {
      const handle = String(item.handle).toLowerCase();
      if (/^[a-z][a-z0-9]*$/.test(handle) && !taken.has(handle)) {
        state.handles.set(item.id, handle);
        taken.add(handle);
        dirty = true;
      }
    }
    assign(item.id, heading(item.text || ""));
  }
  if (dirty) saveIndex();
}

function currentHandle() {
  return state.handles.get(state.active) || "";
}

// Every page a `@handle.name` can read. A locked page contributes no text.
function pageCatalog(forPage = state.active) {
  const pages = [];
  const doc = typeof view !== "undefined" && view ? view.state.doc.toString() : null;
  for (const id of state.order) {
    const concealed = pageConcealed(id);
    const text = concealed ? "" : (id === state.active && doc != null ? doc : shownPlain(id));
    pages.push({
      id,
      handle: state.handles.get(id) || "",
      title: concealed ? LOCKED_PAGE : heading(text),
      text,
      locked: concealed,
      deleted: false,
      elsewhere: false,
    });
  }
  for (const item of loadTrash()) {
    if (state.order.includes(item.id)) continue;
    const locked = isLock(item.text);
    const text = locked ? "" : item.text;
    pages.push({
      id: item.id,
      handle: item.handle || state.handles.get(item.id) || "",
      title: locked ? LOCKED_PAGE : heading(text),
      text,
      locked,
      deleted: true,
      elsewhere: false,
    });
  }
  if (forPage !== "shared") return pages;
  return pages.filter(page => state.shared?.allowed?.get(page.handle.toLowerCase()) === page.id);
}

function pageContext(id, paths = folderPaths()) {
  if (id === "shared") return "Shared · This tab";
  const scope = syncSectionOf(id) === "vault" ? syncPlaces.vaultName || "My pages" : "On this device";
  const handle = !pageConcealed(id) && state.handles.get(id);
  return [scope, paths.get(id), handle && `@${handle}`].filter(Boolean).join(" · ");
}

function folderPaths() {
  const paths = new Map();
  const visit = (nodes, path) => {
    for (const node of nodes) {
      if (node.type === "folder") visit(node.children || [], [...path, node.name]);
      else paths.set(node.id, path.join(" / "));
    }
  };
  visit(state.tree, []);
  return paths;
}

function linkedSources(text, pages) {
  const handles = new Set(referencedHandles(text));
  const matches = new Map();
  for (const page of pages) {
    const key = page.handle.toLowerCase();
    if (!matches.has(key) || matches.get(key).deleted) matches.set(key, page);
    else if (!page.deleted) matches.set(key, { ambiguous: true });
  }
  const allowed = new Map();
  const names = [];
  for (const key of handles) {
    const page = matches.get(key);
    const reason = !page ? "not connected" : page.ambiguous ? "multiple matches"
      : page.deleted ? "recently deleted" : page.locked ? "locked" : "";
    names.push(`@${key} · ${reason || page.title}`);
    if (reason) continue;
    allowed.set(key, page.id);
    if (page.text.includes("@")) for (const other of referencedHandles(page.text)) handles.add(other);
  }
  return { names: names.join("\n"), allowed, missing: allowed.size !== handles.size };
}

function pageIndex(id) {
  return pageCatalog().findIndex((page) => page.id === id);
}

let crossUndo = null;

function writePageEdit(edit) {
  if (state.texts.has(edit.id)) {
    state.texts.set(edit.id, edit.text);
    state.handles.set(edit.id, edit.handle);
    saveSheet(edit.id);
    if (edit.id !== state.active) editorStates.delete(edit.id);
    return;
  }
  const items = loadTrash();
  const item = items.find((t) => t.id === edit.id);
  if (item) {
    item.text = edit.text;
    item.handle = edit.handle;
    saveTrash(items);
  }
  if (edit.handle) state.handles.set(edit.id, edit.handle);
}

function snapshotOthers(edits) {
  const others = [];
  for (const edit of edits) {
    if (edit.id === state.active) continue;
    if (state.texts.has(edit.id)) {
      others.push({ id: edit.id, text: state.texts.get(edit.id), handle: state.handles.get(edit.id) || "" });
    } else {
      const item = loadTrash().find((t) => t.id === edit.id);
      if (item) others.push({ id: edit.id, text: item.text, handle: item.handle || state.handles.get(edit.id) || "" });
    }
  }
  return others;
}

// One undo restores every page a rename rewrote. When the page on screen
// changed, the editor's own undo is that step; otherwise the toast is.
function applyEdits(edits, blurb, cursor) {
  if (!edits?.length) return;
  const id = state.active;
  if (edits.some(edit => edit.id !== id && pageProtected(edit.id))) {
    return toast("A password-protected page would change. Nothing was renamed.");
  }
  const beforeText = view.state.doc.toString();
  const beforeHandle = state.handles.get(id) || "";
  const others = snapshotOthers(edits);
  const mine = edits.find((edit) => edit.id === id);
  const afterText = mine ? mine.text : beforeText;
  crossUndo = { id, beforeText, afterText, beforeHandle, others, edits, armed: true };
  for (const edit of edits) {
    if (edit.id === id) {
      if (edit.handle) state.handles.set(id, edit.handle);
    } else {
      writePageEdit(edit);
    }
  }
  saveIndex();
  if (afterText !== beforeText) {
    applyingRename = true;
    const change = { changes: changedSpan(beforeText, afterText) };
    if (cursor != null) change.selection = { anchor: cursor };
    view.dispatch(change);
    applyingRename = false;
  } else {
    const undo = crossUndo;
    toast(blurb || "Updated", { label: "Undo", run: () => {
      if (crossUndo === undo) restoreCrossUndo();
    } });
    refreshAnswers();
  }
}

function canRestoreEdits(undo) {
  const valid = undo.edits.every(edit => {
    if (edit.id === undo.id) return edit.handle === state.handles.get(edit.id);
    const live = state.texts.has(edit.id);
    const text = live ? state.texts.get(edit.id) : loadTrash().find(item => item.id === edit.id)?.text;
    return edit.id !== state.active && text === edit.text && state.handles.get(edit.id) === edit.handle;
  });
  if (!valid) toast("The affected pages changed. Other pages were left alone.");
  return valid;
}

function restoreCrossUndo() {
  const undo = crossUndo;
  crossUndo = null;
  if (!undo || !canRestoreEdits(undo)) return;
  if (state.active === undo.id && undo.beforeText !== undo.afterText && view.state.doc.toString() === undo.afterText) {
    applyingRename = true;
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: undo.beforeText } });
    applyingRename = false;
  }
  if (undo.edits.some(edit => edit.id === undo.id)) state.handles.set(undo.id, undo.beforeHandle);
  for (const other of undo.others) writePageEdit(other);
  saveIndex();
  renderSidebar();
  refreshAnswers();
}

function noteCrossUndo(update) {
  if (!crossUndo?.armed || crossUndo.id !== state.active) return;
  const undone = update.transactions.some((tr) => tr.isUserEvent("undo"));
  if (!undone || update.state.doc.toString() !== crossUndo.beforeText) return;
  const undo = crossUndo;
  crossUndo = null;
  if (!canRestoreEdits(undo)) return;
  if ((state.handles.get(undo.id) || "") !== undo.beforeHandle) state.handles.set(undo.id, undo.beforeHandle);
  for (const other of undo.others) writePageEdit(other);
  saveIndex();
  renderSidebar();
}

function openHandle(handle) {
  const want = String(handle || "").toLowerCase();
  if (!want) return;
  if (state.active === "shared") {
    const id = state.shared.allowed?.get(want);
    if (id && state.order.includes(id) && state.handles.get(id)?.toLowerCase() === want) select(id);
    else reviewSources("connect");
    return;
  }
  for (const id of state.order) {
    if ((state.handles.get(id) || "").toLowerCase() === want) {
      if (id !== state.active) select(id);
      return;
    }
  }
  const trashed = loadTrash().find((item) => (item.handle || state.handles.get(item.id) || "").toLowerCase() === want);
  if (trashed) showPreview(trashed);
}

function rewriteSpans(text, spans, name) {
  const ordered = [...(spans || [])].sort((a, b) => b[0] - a[0]);
  let out = text;
  for (const [from, to] of ordered) out = out.slice(0, from) + name + out.slice(to);
  return out;
}

function withForeign(edit) {
  if (!edit || edit.collision) return edit;
  const handle = currentHandle();
  if (!handle) return edit;
  let elsewhere = 0;
  let locked = 0;
  let away = 0;
  for (const page of pageCatalog()) {
    if (page.handle.toLowerCase() === handle.toLowerCase()) continue;
    const again = JSON.parse(rewriteVarRefs(page.text, handle, edit.oldName, edit.newName));
    if (!again.count) continue;
    if (page.locked) locked += 1;
    else if (page.elsewhere) away += 1;
    else elsewhere += again.count;
  }
  if (!elsewhere && !locked && !away) return edit;
  edit.message = renameBlurb(edit.oldName, edit.newName, edit.references, elsewhere, locked, away);
  edit.references += elsewhere;
  return edit;
}

function applyDefinition(view, edit) {
  const handle = currentHandle();
  let text = rewriteSpans(view.state.doc.toString(), edit.spans, edit.newName);
  if (handle) text = JSON.parse(rewriteVarRefs(text, handle, edit.oldName, edit.newName)).text;
  const edits = [];
  if (text !== view.state.doc.toString()) edits.push({ id: state.active, text, handle });
  if (!edit.collision && handle) {
    for (const page of pageCatalog()) {
      if (page.id === state.active || page.locked || page.elsewhere) continue;
      const again = JSON.parse(rewriteVarRefs(page.text, handle, edit.oldName, edit.newName));
      if (again.count) edits.push({ id: page.id, text: again.text, handle: page.handle });
    }
  }
  applyEdits(edits, edit.message);
}

function heading(text) {
  const line = (text ?? "").match(/\S[^\n]*/)?.[0] ?? "";
  const t = line.replace(/^[#/\s]+/, "").trim();
  return t || "Untitled";
}

function title(text) {
  const t = heading(text);
  return t.length > 32 ? t.slice(0, 32) + "…" : t;
}

// Other tabs: pick up their changes, unless this tab is mid-edit on the same sheet.
function onStoreWrite(key, value) {
  if (EMBED || typeof key !== "string") return;
  storeAdopt(key, value);
  if (key.startsWith("answers:")) return applyAnswerLayout();
  if (key.startsWith("order:")) return renderSidebar({ keepPlace: true });
  const before = currentText();
  const mine = state.active;
  // A save from another tab reloads the library. The page open in this tab
  // stays as typed, and the next save folds the two copies together.
  const draft = pendingSave && state.texts.get(pendingSave.id);
  load();
  if (pendingSave) {
    if (draft != null && state.texts.has(pendingSave.id)) state.texts.set(pendingSave.id, draft);
    else cancelSave();
  }
  reconcileUnlocks();
  // Each tab keeps its own open sheet.
  if (mine === "shared" || state.order.includes(mine)) state.active = mine;
  if (key === "rates" && calc) useCachedRates();
  if (currentText() === before && (key === "index" || key === TRASH_KEY || key.startsWith("page:"))) {
    refreshLinkedAnswers();
  }
  renderSidebar({ keepPlace: true });
  if (state.active !== mine || currentText() !== before) showSheet({ keepPlace: true });
}
addEventListener("storage", (e) => {
  if (e.key === RESET_NOTICE && e.newValue && !e.newValue.startsWith("pending-")) {
    forgetSharedDraft();
    location.reload();
    return;
  }
  if (!e.key?.startsWith(PREFIX) || e.key === PREFIX + "migrated") return;
  onStoreWrite(e.key.slice(PREFIX.length), e.newValue);
});
try {
  const pagesChannel = new BroadcastChannel(CHANNEL);
  pagesChannel.onmessage = (e) => {
    if (!e.data || e.data.tab === selfTab) return;
    if (e.data.reset) {
      forgetSharedDraft();
      location.reload();
      return;
    }
    if (typeof e.data.key !== "string") return;
    onStoreWrite(e.data.key, e.data.value);
  };
} catch {
  // This tab still has its own copy. Another tab will not push updates here.
}

// ---------------------------------------------------------------------------------
// The sheet on screen.

function currentText() {
  return state.active === "shared" ? state.shared?.text ?? "" : state.texts.get(state.active) ?? "";
}

let pendingSave = null;
let editRevision = 0;
let editedAt = 0;
let hintTimer = null;

function armHintTimer() {
  clearTimeout(hintTimer);
  hintTimer = setTimeout(() => {
    if (!view) return;
    const answers = view.state.field(sheetField).answers;
    view.dispatch({ effects: setResults.of(answers.slice()) });
  }, HINT_IDLE);
}

function hintReady(lineNo) {
  if (typeof view === "undefined" || !view) return true;
  const head = view.state.selection.main.head;
  if (view.state.doc.lineAt(head).number !== lineNo) return true;
  return performance.now() - editedAt >= HINT_IDLE;
}

function syncEmpty() {
  if (!el.empty || !view) return;
  el.empty.hidden = view.state.doc.toString().trim() !== "";
}

function editingText() {
  if (state.active === "shared") return state.shared?.text ?? "";
  if (pageConcealed(state.active)) return "";
  return shownPlain(state.active);
}

function reconcileUnlocks() {
  for (const id of [...plains.keys()]) {
    if (!state.order.includes(id)) {
      forgetPage(id);
      continue;
    }
    const stored = state.texts.get(id) ?? "";
    if (!isLock(stored) && !coveringLock(state.tree, id)) {
      plains.delete(id);
      pageKeys.delete(id);
      continue;
    }
    const key = keyFor(id);
    if (!key || (isLock(stored) && !parseLockResult(lockOpen(key, stored, id)).ok)) forgetPage(id);
  }
}

function onInput() {
  editRevision++;
  editedAt = performance.now();
  armHintTimer();
  noteActivity();
  const previous = editingText();
  const text = view.state.doc.toString();
  if (state.active === "shared") {
    state.shared.text = text;
    rememberSharedDraft();
    refreshSources();
  } else {
    if (keyFor(state.active)) {
      plains.set(state.active, text);
      const sealed = reseal(state.active, text);
      if (sealed) state.texts.set(state.active, sealed);
    } else {
      state.texts.set(state.active, text);
    }
    cancelSave();
    pendingSave = { id: state.active, timer: setTimeout(flushSave, 300) };
  }
  evaluate();
  if (heading(text) !== heading(previous)) renderSidebar();
  syncEmpty();
}

// The other device's lines arrived in the open page. Nothing was typed here, so
// there is nothing to save or send. The answers and the sidebar still follow.
function onRemoteInput() {
  const text = view.state.doc.toString();
  if (keyFor(state.active)) plains.set(state.active, text);
  evaluate();
  renderSidebar({ keepPlace: true });
  syncEmpty();
}

// Each sheet keeps its own editor state while the page is open, so undo stays per sheet.
const editorStates = new Map();
let shownId = null;

// The open editor is the copy the person just typed. A sync refresh can
// replace the saved text for another page; it must not throw this one away.
function rememberOpenEditor() {
  if (!view || shownId == null) return;
  if (shownId !== "shared" && !state.texts.has(shownId)) {
    if (pendingSave?.id === shownId) cancelSave();
    editorStates.delete(shownId);
    return;
  }
  editorStates.set(shownId, view.state);
  if (applyingRemote || shownId === "shared" || pageConcealed(shownId)) return;
  if (pendingSave?.id === shownId) return flushSave();
  const live = view.state.doc.toString();
  if (keyFor(shownId)) {
    plains.set(shownId, live);
    const sealed = reseal(shownId, live);
    if (sealed) state.texts.set(shownId, sealed);
    return;
  }
  if ((state.texts.get(shownId) ?? "") === live) return;
  state.texts.set(shownId, live);
  saveSheet(shownId);
}

function showSheet(sidebarOptions) {
  switchingPage = true;
  closeRename();
  applyAnswerLayout();
  closeRefPrompt();
  closeRenameMenu();
  refBase = null;
  refDismissed = false;
  closePagePreview();
  clearPreview();
  const leaving = shownId !== state.active;
  if (leaving) rememberOpenEditor();
  else if (shownId !== null) editorStates.set(shownId, view.state);
  shownId = state.active;
  latest = null;
  results = [];
  resultsText = "";
  resultsExact = false;
  if (state.active && state.active !== "shared" && pageConcealed(state.active)) {
    editorStates.delete(state.active);
    switchingPage = false;
    showGate();
    if (el.shared) el.shared.hidden = true;
    renderSidebar(sidebarOptions);
    syncEmpty();
    return;
  }
  hideGate();
  if (el.editor && !preview && !pagePreviewOpen) el.editor.hidden = false;
  const text = state.active === "shared" ? (state.shared?.text ?? "") : shownPlain(state.active);
  let es = editorStates.get(state.active);
  if (!es || es.doc.toString() !== text) es = EditorState.create({ doc: text, extensions: editorExtensions });
  view.setState(es);
  view.dispatch({
    selection: es.selection,
    effects: pageFindEffect.of({ query: pageFindBar.hidden ? "" : pageFindInput.value, index: 0 }),
  });
  switchingPage = false;
  el.shared.hidden = EMBED || state.active !== "shared";
  refreshSources();
  showInstall();
  refreshAnswers();
  renderSidebar(sidebarOptions);
  syncEmpty();
}

function select(id) {
  clearPreview();
  if (id !== "shared" && expandTo(state.tree, id)) saveIndex();
  if (id !== state.active) {
    flushSave();
    state.active = id;
    if (id !== "shared") saveIndex();
  }
  showSheet();
  if (pagesReady && !pageConcealed(id)) focusOpenedPage();
  setDrawer(false);
}

function cancelSave() {
  if (!pendingSave) return;
  clearTimeout(pendingSave.timer);
  pendingSave = null;
}

function flushSave() {
  if (!pendingSave) return Promise.resolve(false);
  const { id } = pendingSave;
  cancelSave();
  return saveSheet(id);
}
addEventListener("pagehide", () => {
  flushSave();
  plains.clear();
  pageKeys.clear();
  folderKeys.clear();
});


function syncSidebarRows(rows) {
  const list = el.sheets;
  const key = row => row.dataset.kind ? `${row.dataset.kind}:${row.dataset.id}`
    : row.dataset.syncSection || row.className;
  const old = [...list.children];
  const previous = new Map(old.map(row => [key(row), row]));
  const next = rows.map(row => {
    const same = previous.get(key(row));
    return same?.isEqualNode(row) ? same : row;
  });
  if (old.length === next.length && next.every((row, i) => row === old[i])) return;

  const focused = document.activeElement;
  const anchors = [];
  const bounds = list.scrollTop > 0 && list.getBoundingClientRect();
  let restore;
  for (const row of next) {
    const before = previous.get(key(row));
    if (!before) continue;
    if (before.contains(focused)) {
      restore = [...row.children].find(button => button.className === focused.className);
    }
    if (!bounds || !row.dataset.kind) continue;
    const { top, bottom } = before.getBoundingClientRect();
    if (bottom > bounds.top && top < bounds.bottom) anchors.push({ row, top });
  }

  const kept = new Set(next);
  for (const row of old) if (!kept.has(row)) row.remove();
  let at = list.firstElementChild;
  for (const row of next) {
    if (at?.nextElementSibling === row) {
      at.remove();
      at = row;
    }
    if (row === at) at = at.nextElementSibling;
    else list.insertBefore(row, at);
  }
  if (restore && document.activeElement !== restore) restore.focus({ preventScroll: true });
  const shifts = anchors.map(({ row, top }) => row.getBoundingClientRect().top - top);
  shifts.sort((a, b) => a - b);
  const shift = shifts[Math.floor(shifts.length / 2)];
  if (shift) list.scrollTop += shift;
  if (drag?.active) paintDrop();
}

function entryName(node) {
  return node.type === "folder" ? node.name : pageLabel(node.id);
}

function orderedChildren(folder, order = store.get("order:" + folder.id)) {
  if (order !== "az") return folder.children;
  const collator = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });
  const names = new Map(folder.children.map(node => [node.id, entryName(node)]));
  return [...folder.children].sort((a, b) => collator.compare(names.get(a.id), names.get(b.id)));
}

function emptyFolder(entry) {
  const row = part("div", "empty-folder", part("small", "", "No pages yet"));
  row.dataset.kind = "empty";
  row.dataset.id = entry.id;
  row.style.setProperty("--depth", String(entry.depth));
  const add = command("New page", () => newPageHere(entry.id));
  const move = command("Move a page here…", () => pickPage(entry.id));
  add.prepend(itemIcon("page"));
  move.prepend(itemIcon("move"));
  row.append(add, move);
  return row;
}

function renderSidebar({ keepPlace = false } = {}) {
  renderVaultChoices();
  const rows = [];
  const query = sideSearch.value.trim().toLocaleLowerCase();
  // Search a copy with folders expanded, leaving the saved folder state alone.
  const expanded = nodes => nodes.map(node => node.type === "folder"
    ? { ...node, collapsed: false, children: expanded(node.children || []) } : node);
  const tree = query ? expanded(state.tree) : state.tree;
  if (state.shared) rows.push(pageRow("shared", state.shared.text, true, 0));
  const appendTree = nodes => {
    for (const entry of visible(nodes, orderedChildren)) {
      if (entry.type === "folder") {
        rows.push(folderRow(entry));
        if (!query && !entry.collapsed && entry.empty) rows.push(emptyFolder(entry));
      } else rows.push(pageRow(entry.id, shownPlain(entry.id), false, entry.depth, syncPlaces ? "synced" : null));
    }
  };
  if (!syncPlaces) {
    appendTree(tree);
  } else {
    const local = new Set(syncPlaces.localIds || []);
    const known = new Set(pageIds(state.tree));
    for (const id of sidePick) if (!known.has(id)) sidePick.delete(id);
    const vaultIds = [];
    const hereIds = [];
    for (const id of pageIds(state.tree)) {
      if (!state.texts.has(id)) continue;
      (local.has(id) ? hereIds : vaultIds).push(id);
    }
    if (sidePick.size) rows.push(sidePickNote());
    if (sideScope === "all") rows.push(sideCaption(syncPlaces.vaultName || "My pages", "vault", vaultIds.length));
    if (sideScope !== "local" && (query || sideScope !== "all" || !sideCollapsed.vault)) {
      appendTree(syncedTree(tree, local));
    }
    if (sideScope === "all") rows.push(sideCaption("On this device", "local", hereIds.length));
    if (sideScope !== "vault" && (query || sideScope !== "all" || !sideCollapsed.local)) {
      for (const id of hereIds) rows.push(pageRow(id, shownPlain(id), false, 0, "local"));
    }
  }
  const fill = document.createElement("div");
  fill.className = "side-fill";
  const matching = query ? rows.filter(row => row.classList.contains("side-row") && row.querySelector(".side-name")?.textContent.toLocaleLowerCase().includes(query)) : rows;
  if (query && syncPlaces && sideScope === "all") {
    for (const row of matching) {
      const label = document.createElement("small");
      label.className = "side-vault-badge";
      label.textContent = syncSectionOf(row.dataset.id) === "local" ? "On this device" : (syncPlaces.vaultName || "My pages");
      row.append(label);
    }
  }
  if (!matching.length) {
    const hint = document.createElement("p");
    hint.className = "side-sync-hint";
    hint.textContent = query ? "No matching pages." : "No pages in this vault.";
    matching.push(hint);
  }
  if (keepPlace) syncSidebarRows([...matching, fill]);
  else {
    el.sheets.replaceChildren(...matching, fill);
    paintDrop();
  }
  if (!preview && !pagePreviewOpen) {
    const name = state.active === "shared" ? title(state.shared?.text ?? "") : pageConcealed(state.active) ? LOCKED_PAGE : title(shownPlain(state.active));
    if (el.title.textContent !== name) el.title.textContent = name;
    noteHeading();
    if (document.title !== `${name} · Omacus`) document.title = `${name} · Omacus`;
  }
  renderDeleted();
  if (!el.switcher.hidden) renderSwitcher();
  if (pagePreviewOpen) refreshPagePreview();
  if (preview && !scopedTrash().some(item => item.id === preview.id && item.text === preview.text)) clearPreview();
  refreshPendingNotice();
  checkItemTarget();
}

function sideRow(kind, id, depth) {
  const row = document.createElement("div");
  row.className = "side-row";
  row.dataset.kind = kind;
  row.dataset.id = id;
  if (id === itemTarget) row.dataset.target = "true";
  row.style.setProperty("--depth", String(depth));
  return row;
}

function svgEl(name, attrs) {
  const el = document.createElementNS("http://www.w3.org/2000/svg", name);
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
  return el;
}

function lockIcon(open) {
  const svg = svgEl("svg", {
    class: open ? "lock-ico open" : "lock-ico",
    viewBox: "0 0 24 24",
    "aria-hidden": "true",
  });
  svg.append(
    svgEl("rect", { x: "6", y: "11", width: "12", height: "9", rx: "1.5" }),
    svgEl("path", { d: open ? "M8 11V8a4 4 0 0 1 8 0" : "M8 11V8a4 4 0 0 1 8 0v3" }),
  );
  return svg;
}

function chevronIcon() {
  const svg = svgEl("svg", { viewBox: "0 0 24 24", "aria-hidden": "true" });
  svg.append(svgEl("path", { d: "M9 6l6 6-6 6" }));
  return svg;
}

function dotsIcon() {
  const svg = svgEl("svg", { viewBox: "0 0 24 24", "aria-hidden": "true" });
  svg.append(
    svgEl("circle", { cx: "6", cy: "12", r: "1.5" }),
    svgEl("circle", { cx: "12", cy: "12", r: "1.5" }),
    svgEl("circle", { cx: "18", cy: "12", r: "1.5" }),
  );
  return svg;
}

function shareIcon() {
  const svg = svgEl("svg", { class: "ios-share", viewBox: "0 0 24 24", "aria-label": "Share" });
  svg.append(
    svgEl("path", { d: "M12 15V3M8 7l4-4 4 4" }),
    svgEl("path", { d: "M7 10H5v11h14V10h-2" }),
  );
  return svg;
}

function moreButton(label) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "row-more";
  button.setAttribute("aria-label", label);
  button.setAttribute("aria-haspopup", "menu");
  button.append(dotsIcon());
  return button;
}

function pageRow(id, text, shared, depth, place) {
  const row = sideRow(shared ? "shared" : "page", id, depth);
  const name = document.createElement("button");
  name.type = "button";
  name.className = "side-name";
  const labelText = shared ? heading(text) : pageLabel(id);
  const label = document.createElement("span");
  label.textContent = labelText;
  name.title = labelText;
  name.append(label);
  if (!shared && (isLock(state.texts.get(id) ?? "") || coveringLock(state.tree, id))) {
    const icon = document.createElement("span");
    icon.className = "lock-mark";
    icon.append(lockIcon(!pageConcealed(id)));
    name.append(icon);
  }
  if (shared) {
    const tag = document.createElement("i");
    tag.className = "shared-tag";
    tag.textContent = "shared";
    name.append(tag);
  }
  row.append(name);
  if (!shared && place) row.dataset.place = place === "local" ? "local" : "synced";
  if (!shared && sidePick.has(id)) row.dataset.picked = "1";
  if (!shared) row.append(moreButton(`Page menu for ${labelText}`));
  if (id === state.active && !preview) row.setAttribute("aria-current", "true");
  return row;
}

function folderRow(entry) {
  const row = sideRow("folder", entry.id, entry.depth);
  if (entry.collapsed) row.dataset.collapsed = "1";
  const chevron = document.createElement("button");
  chevron.type = "button";
  chevron.className = "chevron";
  chevron.setAttribute("aria-expanded", String(!entry.collapsed));
  chevron.setAttribute("aria-label", entry.collapsed ? "Expand folder" : "Collapse folder");
  chevron.append(chevronIcon());
  const name = document.createElement("button");
  name.type = "button";
  name.className = "side-name";
  const label = document.createElement("span");
  label.textContent = entry.name || "Folder";
  name.title = entry.name || "Folder";
  name.append(label);
  if (entry.locked) {
    const icon = document.createElement("span");
    icon.className = "lock-mark";
    icon.append(lockIcon(folderKeys.has(entry.id)));
    name.append(icon);
  }
  row.append(chevron, name, moreButton(`Folder menu for ${entry.name}`));
  return row;
}

const TRASH_KEY = "trash";
const TRASH_CAP = 30;

function loadTrash() {
  try {
    const raw = JSON.parse(store.get(TRASH_KEY) || "[]");
    return Array.isArray(raw) ? raw.filter((t) => t && t.id && typeof t.text === "string") : [];
  } catch {
    return [];
  }
}

function saveTrash(items) {
  store.set(TRASH_KEY, JSON.stringify(items.slice(0, TRASH_CAP)));
}

// Pages deleted forever on this device. Sync still lists them, so they are
// remembered here and left out when the shared list is read.
const PURGED_KEY = "trash-purged";
const PURGED_CAP = 500;

const SHARED_PURGES_KEY = "sync-trash-purged";

function loadPurged(key = PURGED_KEY) {
  try {
    const raw = JSON.parse(store.get(key) || "[]");
    return Array.isArray(raw) ? raw.filter((id) => typeof id === "string" && id) : [];
  } catch {
    return [];
  }
}

function rememberSharedPurges(ids) {
  const existing = loadPurged(SHARED_PURGES_KEY);
  const next = [...new Set([...existing, ...ids])];
  if (next.length === existing.length) return false;
  store.set(SHARED_PURGES_KEY, JSON.stringify(next));
  return true;
}

function notePurged(ids) {
  const next = [...new Set([...ids, ...loadPurged()])].slice(0, PURGED_CAP);
  store.set(PURGED_KEY, JSON.stringify(next));
  if (rememberSharedPurges(ids.filter((id) => syncSectionOf(id) === "vault"))) noteSyncEdit();
}

// A page that is back in the sidebar was restored somewhere. It can be
// deleted, and deleted forever, again.
function forgetPurged(live) {
  const have = loadPurged();
  const next = have.filter((id) => !live.includes(id));
  if (next.length !== have.length) store.set(PURGED_KEY, JSON.stringify(next));
}

// Synced trash removals also reach the other devices.
function foreverNote() {
  return syncPlaces ? " This also removes synced pages from Recently deleted on your other devices." : "";
}

// Recently deleted is one row until it is opened, so it never crowds the pages
// out of the sidebar. The rows scroll inside their own box.
const TRASH_OPEN = "trash-open";
let shownTrash;

function renderDeleted() {
  if (!el.deleted) return;
  const items = scopedTrash();
  const open = store.get(TRASH_OPEN) === "1" || items.some((item) => preview?.id === item.id);
  const key = JSON.stringify([open, preview?.id, items.map(item => item.id)]);
  const trash = store.get(TRASH_KEY);
  if (shownTrash?.key === key && shownTrash.trash === trash) return;
  shownTrash = { key, trash };
  el.deleted.hidden = false;
  el.deleted.replaceChildren();
  const head = document.createElement("button");
  head.type = "button";
  head.className = "side-section deleted-head";
  head.setAttribute("aria-expanded", String(open));
  head.setAttribute("aria-controls", "deleted-rows");
  const mark = document.createElement("span");
  mark.className = "chevron";
  mark.append(chevronIcon());
  const label = document.createElement("span");
  label.textContent = items.length ? `Recently deleted · ${items.length}` : "Recently deleted";
  head.append(mark, label);
  head.addEventListener("click", () => {
    store.set(TRASH_OPEN, open ? "0" : "1");
    if (open && preview) clearPreview();
    renderDeleted();
  });
  const rows = document.createElement("div");
  rows.className = "deleted-rows";
  rows.id = "deleted-rows";
  rows.hidden = !open;
  const empty = document.createElement("button");
  empty.type = "button";
  empty.className = "deleted-empty";
  empty.textContent = "Empty Recently deleted…";
  empty.addEventListener("click", askEmptyTrash);
  if (items.length) rows.append(empty);
  else {
    const hint = document.createElement("p");
    hint.className = "side-sync-hint";
    hint.textContent = "No deleted pages in this vault.";
    rows.append(hint);
  }
  for (const item of items) {
    const b = document.createElement("button");
    b.type = "button";
    b.dataset.trashId = item.id;
    const name = isLock(item.text) ? LOCKED_PAGE : heading(item.text);
    b.textContent = name;
    b.title = name;
    if (preview?.id === item.id) b.setAttribute("aria-current", "true");
    b.addEventListener("click", () => showPreview(item));
    rows.append(b);
  }
  el.deleted.append(head, rows);
}

let preview = null;

function showPreview(item) {
  closePagePreview();
  closeMenu();
  closeRowMenu();
  preview = item;
  const locked = isLock(item.text);
  const name = locked ? LOCKED_PAGE : heading(item.text);
  if (el.preview) el.preview.hidden = false;
  if (el.previewTitle) el.previewTitle.textContent = `${name} · ${locked ? "Locked" : pageContext(item.id)}`;
  if (el.previewBody) {
    el.previewBody.hidden = false;
    el.previewBody.scrollTop = 0;
    el.previewBody.textContent = locked
      ? "This page is locked. Restore it and enter the password to read it."
      : item.text;
  }
  if (el.editor) el.editor.hidden = true;
  hideGate();
  if (el.title) el.title.textContent = name;
  el.title.classList.remove("in-page");
  document.title = `${locked ? LOCKED_PAGE : title(item.text)} · Omacus`;
  setDrawer(false);
  renderSidebar({ keepPlace: true });
  $('[data-action="back-trash"]').focus();
}

function backToTrash(id) {
  clearPreview();
  if (matchMedia("(max-width: 760px)").matches) setDrawer(true);
  const origin = $$("[data-trash-id]").find(button => button.dataset.trashId === id);
  (origin || $(".deleted-head")).focus();
}

function clearPreview() {
  if (!preview) return;
  preview = null;
  if (el.preview) el.preview.hidden = true;
  el.previewBody.hidden = true;
  el.previewBody.textContent = "";
  if (pageConcealed(state.active)) showGate();
  else if (el.editor && !pagePreviewOpen) el.editor.hidden = false;
  renderSidebar({ keepPlace: true });
  syncEmpty();
}

// Ctrl+P: the page rendered as notes, with each answer in brackets. This is what
// prints. Esc, or Edit, returns to the plain-text page.
let pagePreviewOpen = false;

function openPagePreview(id = state.active, row = null, fromSearch = false) {
  if (preview || !id || pageConcealed(id) || (id === "shared" ? !state.shared : !state.texts.has(id))) return;
  closeMenu();
  closeRowMenu();
  const drawer = el.page.classList.contains("drawer");
  if (drawer) setDrawer(false);
  output = { id, row, fromSearch, drawer };
  applyAnswerLayout();
  el.editor.inert = true;
  pagePreviewOpen = true;
  el.pagePreview.hidden = false;
  el.pagePreviewBody.scrollTop = 0;
  $('[name="output"][value="snapshot"]').checked = true;
  $("[data-output-status]").textContent = "";
  refreshPagePreview();
  $('[data-action="close-preview"]').focus();
}

function closePagePreview(back = false) {
  if (!pagePreviewOpen) return;
  const { id, row, drawer, fromSearch } = output;
  output = null;
  pagePreviewOpen = false;
  el.pagePreview.hidden = true;
  for (const part of ["rendered", "formulas", "output-sources", "output-context", "output-status"]) {
    $(`[data-${part}]`).replaceChildren();
  }
  renderSidebar({ keepPlace: true });
  if (!back) return;
  if (drawer) setDrawer(true);
  if (fromSearch) return openSwitcher(true);
  const origin = row && (row.isConnected ? row : $$(".side-row").find(r => r.dataset.id === id));
  if (origin) origin.querySelector(".row-more")?.focus({ preventScroll: true });
  else if (pageConcealed(state.active)) el.gatePassword.focus();
  else if (el.editor.inert) review.focus();
  else view.focus();
}

function togglePagePreview() {
  if (refuseConcealed()) return;
  if (pagePreviewOpen) {
    closePagePreview(true);
  } else {
    openPagePreview();
  }
}

function safeLink(href) {
  return href.startsWith("https://") || href.startsWith("http://") || href.startsWith("mailto:");
}

function appendInlines(parent, inlines) {
  for (const inline of inlines || []) {
    if (inline.t === "strong" || inline.t === "em" || inline.t === "code") {
      const tag = inline.t === "strong" ? "strong" : inline.t === "em" ? "em" : "code";
      const node = document.createElement(tag);
      node.textContent = inline.s || "";
      parent.append(node);
    } else if (inline.t === "link" && safeLink(inline.href || "")) {
      const link = document.createElement("a");
      link.href = inline.href;
      link.target = "_blank";
      link.rel = "noopener noreferrer";
      link.textContent = inline.s || "";
      parent.append(link);
    } else {
      parent.append(document.createTextNode(inline.s || ""));
    }
  }
}

function appendRich(parent, rich, prefix) {
  const expr = document.createElement("span");
  expr.className = "expr";
  if (prefix) expr.append(prefix);
  const bodyEmpty = !(rich?.inlines || []).some((inline) => inline.t !== "text" || inline.s);
  if (!bodyEmpty) appendInlines(expr, rich.inlines);
  if (rich?.comment != null) {
    const note = document.createElement("span");
    note.className = "note";
    if (rich.comment) note.textContent = rich.comment;
    else note.append(document.createElement("br"));
    expr.append(note);
  }
  parent.append(expr);
  if (rich?.answer) {
    const pill = document.createElement("button");
    pill.type = "button";
    pill.className = "pill";
    pill.dataset.value = rich.answer;
    pill.textContent = `[ ${rich.answer} ]`;
    pill.title = "Click to copy";
    pill.addEventListener("click", () => {
      copy(pill.dataset.value || pill.textContent).then(() => toast(copiedMessage(pill.dataset.value)));
    });
    parent.append(pill);
  }
}

function renderPreview(host, blocks) {
  host.replaceChildren();
  const article = document.createElement("article");
  article.className = "md";
  for (const block of blocks || []) {
    if (block.t === "heading") {
      const level = Math.min(6, Math.max(1, Number(block.level) || 1));
      const heading = document.createElement(`h${level}`);
      appendRich(heading, block.rich);
      article.append(heading);
    } else if (block.t === "lines") {
      for (const rich of block.rows || []) {
        const p = document.createElement("p");
        p.className = "line";
        appendRich(p, rich);
        article.append(p);
      }
    } else if (block.t === "blank") {
      const p = document.createElement("p");
      p.className = "line blank";
      p.append(document.createElement("br"));
      article.append(p);
    } else if (block.t === "list") {
      const list = document.createElement(block.ordered ? "ol" : "ul");
      (block.items || []).forEach((item, i) => {
        const li = document.createElement("li");
        if (item.number) li.value = item.number;
        if (item.checked != null) li.className = "task";
        const mark = document.createElement("span");
        if (item.checked == null) {
          mark.className = "mark";
          mark.textContent = block.ordered ? `${item.number || i + 1}. ` : "• ";
        }
        if (item.checked != null) {
          const box = document.createElement("input");
          box.type = "checkbox";
          box.disabled = true;
          box.checked = !!item.checked;
          mark.append(box);
        }
        appendRich(li, item.rich, mark.childNodes.length || mark.textContent ? mark : null);
        list.append(li);
      });
      article.append(list);
    } else if (block.t === "code") {
      const pre = document.createElement("pre");
      pre.className = "code";
      const code = document.createElement("code");
      code.textContent = (block.lines || []).join("\n");
      pre.append(code);
      article.append(pre);
    } else if (block.t === "quote") {
      const quote = document.createElement("blockquote");
      for (const rich of block.rows || []) {
        const p = document.createElement("p");
        p.className = "line";
        appendRich(p, rich);
        quote.append(p);
      }
      article.append(quote);
    } else if (block.t === "table") {
      const table = document.createElement("table");
      (block.rows || []).forEach((row, n) => {
        const tr = document.createElement("tr");
        const cell = block.header && n === 0 ? "th" : "td";
        for (const inlines of row) {
          const td = document.createElement(cell);
          appendInlines(td, inlines);
          tr.append(td);
        }
        table.append(tr);
      });
      article.append(table);
    }
  }
  host.append(article);
}

function refreshPagePreview() {
  if (!pagePreviewOpen || !el.pagePreviewBody || !engineReady) return;
  const { id } = output;
  if (pageConcealed(id) || (id === "shared" ? !state.shared : !state.order.includes(id))) {
    closePagePreview();
    return;
  }
  const active = id === state.active && shownId === id;
  const text = active ? view.state.doc.toString() : shownPlain(id);
  const pages = text.includes("@") ? pageCatalog(id) : null;
  const sources = linkedSources(text, pages || []);
  const answers = active ? view.state.field(sheetField).answers.map(answer => answer?.stale ? null : answer)
    : JSON.parse(pageLayout({ sheet: id, handle: state.handles.get(id) || "", text, pages }));
  const ready = !active || resultsExact;
  const lines = sources.names && text.split("\n");
  const incomplete = sources.missing || (lines && answers.some((answer, i) =>
    answer?.hint && referencedHandles(lines[i] || "").length));
  const link = $('[name="output"]:checked').value === "link";
  const name = heading(text);
  el.title.textContent = title(text);
  document.title = `${title(text)} · Omacus`;
  $("[data-output-context]").textContent = pageContext(id);
  $("[data-formulas]").hidden = !link;
  $("[data-formulas]").textContent = link ? text : "";
  $("[data-rendered]").hidden = link;
  const note = $("[data-output-sources]");
  note.hidden = !sources.names;
  note.textContent = sources.names ? [
    incomplete && "Some linked values are unavailable. Answers may be incomplete.",
    "Linked pages aren’t included:",
    sources.names,
    link ? "The link contains formulas, not answers. Missing or different pages can change results."
      : "Handles and calculated values are visible in the copy.",
  ].filter(Boolean).join("\n") : "";
  const send = $('[data-action="copy-output"]');
  send.textContent = link ? "Copy link" : "Copy with answers";
  send.disabled = !link && (!ready || !!incomplete);
  Object.assign(output, { text, answers, name, link });
  for (const action of ["print-preview", "export-preview"]) {
    $(`[data-action="${action}"]`).disabled = !ready && !link;
  }
  let blocks = [];
  try {
    blocks = JSON.parse(previewBlocks(text, JSON.stringify(answers)));
  } catch {
    blocks = [];
  }
  renderPreview($("[data-rendered]"), blocks);
}

$$(".output-options input").forEach(radio => radio.addEventListener("change", () => {
  $("[data-output-status]").textContent = "";
  refreshPagePreview();
}));

async function copyOutput() {
  if (!output || $('[data-action="copy-output"]').disabled) return;
  const target = output;
  const { text, name, link, answers } = target;
  const payload = link ? sharePageUrl(shareEncode(text)) : layoutAnswers(text, JSON.stringify(answers), false);
  const copied = await copy(payload);
  if (target !== output || output.link !== link) return;
  const long = link && payload.length > 2000 ? " Some apps may cut off this long link." : "";
  $("[data-output-status]").textContent = copied
    ? `${link ? "Link" : "Snapshot"} copied for “${name}” · ${pageContext(target.id)}.${long}`
    : "Couldn’t copy. Allow clipboard access and try again.";
}

function printPagePreview() {
  if (!output || $('[data-action="print-preview"]').disabled) return;
  // The browser picks the folder and whether to replace a file. The title is
  // the page name, so Save as PDF suggests that instead of "Omacus".
  const previous = document.title;
  document.title = output.name;
  const restore = () => {
    if (output) document.title = previous;
    removeEventListener("afterprint", restore);
  };
  addEventListener("afterprint", restore);
  window.print();
}

function restoreTrashed(id) {
  const items = loadTrash();
  const item = items.find((t) => t.id === id);
  if (!item || state.order.includes(id) || (preview && preview.text !== item.text)) return;
  clearPreview();
  saveTrash(items.filter((t) => t.id !== id));
  dropPlaceholder();
  state.texts.set(id, item.text);
  if (!pageIds(state.tree).includes(id)) state.tree.unshift({ type: "page", id });
  syncOrder();
  saveSheet(id);
  state.active = id;
  saveIndex();
  showSheet();
  if (!isLock(item.text)) focusOpenedPage();
  toast(`Restored “${pageLabel(id)}”.`);
  syncRestored(id);
}

// ---------------------------------------------------------------------------------
// The editor: CodeMirror (editor.js, bundled by site/tools/editor). Lines wrap at the
// reading width. Each answer floats at the right edge of its line, unless Settings hides
// that column: then the answer sits inline after the line. A long line still drops
// the answer onto the row below.

const setResults = StateEffect.define();

class Answer extends WidgetType {
  constructor(r) {
    super();
    this.r = r;
  }
  eq(other) {
    return other.r.display === this.r.display && other.r.color === this.r.color && !other.r.stale === !this.r.stale;
  }
  toDOM() {
    const span = document.createElement("span");
    span.className = this.r.stale ? "res stale" : "res";
    if (!this.r.stale) span.title = "Click to copy";
    const swatch = swatchOr(this.r.color);
    if (swatch) span.append(swatch);
    span.append(answerLabel(this.r.display));
    span.addEventListener("mousedown", (e) => e.preventDefault());
    if (!this.r.stale) span.addEventListener("click", () => copyAnswer(span, this.r.display));
    return span;
  }
  ignoreEvent() {
    return true;
  }
}

// Why a line has no answer ("Can't divide by zero"), shown quietly in its place.
class Note extends WidgetType {
  constructor(text, hint) {
    super();
    this.text = text;
    this.hint = !!hint;
  }
  eq(other) {
    return other.text === this.text && other.hint === this.hint;
  }
  toDOM() {
    const span = document.createElement("span");
    span.className = this.hint ? "res note hint" : "res note";
    if (this.hint) span.title = this.text;
    else span.textContent = this.text;
    return span;
  }
}

function copyAnswer(span, display) {
  copy(display).then(() => {
    span.classList.add("copied");
    toast(`Copied ${display}`);
    setTimeout(() => span.classList.remove("copied"), 900);
  });
}

function highlight(doc, previous, changes) {
  const vars = definedVars(doc.toString());
  const reuse = previous && vars.size === previous.vars.size && [...vars].every(name => previous.vars.has(name));
  let from = 0;
  let to = doc.length;
  if (reuse) {
    from = doc.length;
    to = 0;
    changes.iterChangedRanges((_a, _b, start, end) => {
      from = Math.min(from, doc.lineAt(start).from);
      to = Math.max(to, doc.lineAt(end).to);
    });
  }
  const marks = [];
  const last = doc.lineAt(to).number;
  for (let n = doc.lineAt(from).number; n <= last; n++) {
    const line = doc.line(n);
    for (const [start, end, cls] of lineSpans(line.text, vars)) {
      if (end > start) marks.push(Decoration.mark({ class: cls }).range(line.from + start, line.from + end));
    }
  }
  const deco = reuse ? previous.deco.map(changes).update({
    filterFrom: from, filterTo: to, filter: () => false, add: marks,
  }) : Decoration.set(marks);
  return { vars, deco };
}

const syntaxField = StateField.define({
  create: state => highlight(state.doc),
  update: (value, tr) => tr.docChanged ? highlight(tr.newDoc, value, tr.changes) : value,
  provide: field => EditorView.decorations.from(field, value => value.deco),
});

function decorate(doc, answers) {
  const out = new RangeSetBuilder();
  for (let n = 1; n <= answers.length; n++) {
    const r = answers[n - 1];
    if (!r?.display && !r?.note) continue;
    const line = doc.line(n);
    if (r?.display) out.add(line.to, line.to, Decoration.widget({ widget: new Answer(r), side: 1 }));
    else if (r?.note && !r.stale && (!r.hint || hintReady(n))) {
      out.add(line.to, line.to, Decoration.widget({ widget: new Note(r.note, r.hint), side: 1 }));
    } else if (r?.hint && r.note && !r.stale) armHintTimer();
  }
  return out.finish();
}

// Answers for one text moved to where their lines are in another, while the new
// answers are on their way (the engine's `realign`): lines unchanged from the top and
// from the bottom keep theirs, those below the edit marked stale, and the lines that
// changed have none yet. `fresh` answers (worked out for `oldLines`, maybe only the
// first lines' so far) are used where there are some, and `fallback` (already lined
// up with `newLines`) where not, stale.
function realign(oldText, answers, newText, fallback = []) {
  const map = realignMap(oldText, newText);
  return [...map].map((j, i) => {
    const from = j >= 0 ? j : j <= -2 ? -2 - j : -1;
    const r = from >= 0 ? answers[from] : undefined;
    if (r) return j <= -2 && !r.stale ? { ...r, stale: true } : r;
    const old = fallback[i];
    return old && !old.stale ? { ...old, stale: true } : old;
  });
}

const sheetField = StateField.define({
  create: (st) => ({ answers: [], deco: decorate(st.doc, []) }),
  update(value, tr) {
    let answers = value.answers;
    const fresh = tr.effects.some((e) => e.is(setResults));
    for (const e of tr.effects) if (e.is(setResults)) answers = e.value;
    if (!fresh && tr.docChanged && answers.length) {
      answers = realign(tr.startState.doc.toString(), answers, tr.state.doc.toString());
    }
    if (answers === value.answers && !tr.docChanged) return value;
    return { answers, deco: decorate(tr.state.doc, answers) };
  },
  provide: (f) => EditorView.decorations.from(f, (v) => v.deco),
});

// Autocomplete: the engine's suggestions for the word being typed.
function completions(ctx) {
  if (!calc) return null;
  const doc = ctx.state.doc.toString();
  const found = JSON.parse(calc.suggestAt(doc, ctx.pos, JSON.stringify(pageCatalog())));
  if (!found) return null;
  // Enter accepts the page picker and the variables that follow `@handle.`.
  const atPick = /(?:^|[^A-Za-z0-9_])@[A-Za-z0-9]*\.?[A-Za-z0-9_]*$/.test(doc.slice(0, ctx.pos));
  if (atPick) explicitCompletion = true;
  return {
    from: found.start,
    filter: false,
    options: found.items.map((item) => ({
      label: item.text,
      detail: item.kind === "page" || (atPick && item.kind === "variable")
        ? item.detail
        : `${item.kind === "zone" ? "time zone" : item.kind} · ${item.detail}`,
      type: item.kind,
      apply(view, completion, from, to) {
        const insert = completion.label;
        view.dispatch({
          changes: { from, to, insert },
          selection: { anchor: from + insert.length },
          userEvent: "input",
        });
        if (completion.type === "page") {
          explicitCompletion = true;
          requestAnimationFrame(() => startCompletion(view));
        }
      },
    })),
  };
}

// Enter accepts only after Ctrl+Space. Typing still opens the list, and Tab
// accepts it, but Enter stays a newline so "3 km in" cannot become "inch".
let explicitCompletion = false;
let armingExplicit = false;

function hoverBlocked() {
  return !!renamePop || !!renameMenu || !!refPrompt || !!(el.lock && !el.lock.hidden);
}

function hoverSource(view, pos) {
  if (!calc || hoverBlocked() || completionOpen(view.state)) return null;
  const doc = view.state.doc.toString();
  const found = JSON.parse(calc.hoverValueWith(doc, pos, currentHandle(), JSON.stringify(pageCatalog())));
  if (!found) return null;
  return {
    pos: found.start,
    end: found.end,
    above: true,
    create() {
      const dom = document.createElement("div");
      dom.className = "hover-card";
      const value = document.createElement("div");
      value.className = "hover-value";
      value.textContent = found.value;
      dom.append(value);
      if (found.sourceTitle || found.sourceHandle) {
        const src = document.createElement("div");
        src.className = "hover-source";
        const name = found.sourceTitle || found.sourceHandle;
        src.textContent = `from ${name}`;
        dom.append(src);
      }
      if (found.usedBy) {
        const used = document.createElement("div");
        used.className = "hover-source";
        used.textContent = found.usedBy === 1 ? "Used by 1 other page" : `Used by ${found.usedBy} other pages`;
        dom.append(used);
      }
      if (found.sourceHandle) {
        dom.addEventListener("mousedown", (event) => {
          event.preventDefault();
          openHandle(found.sourceHandle);
        });
      }
      return {
        dom,
        resize: false,
        positioned() {
          placeHoverCard(view, dom, found.start);
        },
      };
    },
  };
}

// One card, above the token. Below only when the window has no room above it,
// so a second line cannot spill onto the next row of the page.
function placeHoverCard(view, dom, at) {
  const host = dom.closest(".cm-tooltip");
  if (!host) return;
  const token = view.coordsAtPos(at);
  if (!token) return;
  const rect = host.getBoundingClientRect();
  if (rect.width < 1 || rect.height < 1) return;
  const gap = 6;
  const margin = 8;
  let top = token.top - rect.height - gap;
  if (top < margin) top = token.bottom + gap;
  let left = token.left;
  if (left + rect.width > window.innerWidth - margin) {
    left = Math.max(margin, window.innerWidth - margin - rect.width);
  }
  if (left < margin) left = margin;
  const fixed = getComputedStyle(host).position === "fixed";
  const origin = fixed
    ? { top: 0, left: 0 }
    : (host.offsetParent || host.parentElement)?.getBoundingClientRect() || { top: 0, left: 0 };
  const nextTop = top - origin.top;
  const nextLeft = left - origin.left;
  const curTop = parseFloat(host.style.top);
  const curLeft = parseFloat(host.style.left);
  if (!Number.isFinite(curTop) || Math.abs(curTop - nextTop) > 1) host.style.top = `${nextTop}px`;
  if (!Number.isFinite(curLeft) || Math.abs(curLeft - nextLeft) > 1) host.style.left = `${nextLeft}px`;
}

// F2 or the right-click menu: one field, Enter applies. Not a hover popup.
let renamePop = null;
let refPrompt = null;
let applyingRename = false;
// The page before a definition rename started. Typing the new name one letter
// at a time still compares against this, so the uses of the old name stay found.
let refBase = null;
let refDismissed = false;

function closeRename() {
  renamePop?.remove();
  renamePop = null;
}

function openRename(view, utf16) {
  if (!calc) return false;
  const doc = view.state.doc.toString();
  const found = JSON.parse(bindingAt(doc, utf16));
  if (!found) return false;
  closeRename();
  closeRefPrompt();
  refBase = null;
  refDismissed = false;
  const host = document.createElement("div");
  host.className = "rename-pop";
  const input = document.createElement("input");
  input.type = "text";
  input.spellcheck = false;
  input.autocapitalize = "off";
  input.autocorrect = "off";
  input.autocomplete = "off";
  input.enterKeyHint = "done";
  input.setAttribute("aria-label", "New name");
  input.value = found.name;
  const err = document.createElement("div");
  err.className = "rename-error";
  host.append(input, err);
  document.querySelector("[data-editor]").append(host);
  const place = () => placePop(view, host, found.start);
  place();
  input.focus();
  input.select();
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      if (input.value.trim() === found.name) {
        closeRename();
        view.focus();
        return;
      }
      const pages = JSON.stringify(pageCatalog());
      const source = pageIndex(state.active);
      const result = JSON.parse(propagateRename(pages, source, utf16, input.value));
      if (result.error) {
        if (result.error === "none") {
          closeRename();
          view.focus();
          return;
        }
        err.textContent = result.message;
        input.focus();
        return;
      }
      applyEdits(result.edits, result.blurb, result.cursor);
      closeRename();
      view.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeRename();
      view.focus();
    }
  });
  const note = document.createElement("div");
  note.className = "rename-note";
  host.append(note);
  const showBlurb = () => {
    err.textContent = "";
    note.textContent = "";
    if (!calc || input.value.trim() === found.name) return;
    try {
      const result = JSON.parse(propagateRename(JSON.stringify(pageCatalog()), pageIndex(state.active), utf16, input.value));
      if (result.error) err.textContent = result.message;
      else if (result.blurb) note.textContent = result.blurb;
    } catch {}
  };
  input.addEventListener("input", showBlurb);
  renamePop = host;
  view.dispatch({});
  return true;
}

function closeRefPrompt() {
  refPrompt?.remove();
  refPrompt = null;
}

function placePop(view, host, at) {
  const coords = view.coordsAtPos(at);
  const box = document.querySelector("[data-editor]").getBoundingClientRect();
  if (!coords) return;
  host.style.top = `${coords.bottom - box.top + 4}px`;
  const width = host.offsetWidth || 160;
  const maxLeft = Math.max(8, box.width - width - 8);
  host.style.left = `${Math.min(Math.max(8, coords.left - box.left), maxLeft)}px`;
}

function placeRefPrompt(view, host) {
  placePop(view, host, view.state.selection.main.head);
}

function showRefPrompt(view, edit) {
  const mode = edit.collision || !edit.references ? "msg" : "apply";
  if (refPrompt && refPrompt.dataset.mode === mode) {
    const label = refPrompt.querySelector(".ref-update, .ref-msg");
    if (label) label.textContent = edit.message;
    refPrompt._edit = edit;
    placeRefPrompt(view, refPrompt);
    return;
  }
  closeRefPrompt();
  const host = document.createElement("div");
  host.className = "ref-prompt";
  host.dataset.mode = mode;
  host._edit = edit;
  if (mode === "msg") {
    const msg = document.createElement("span");
    msg.className = "ref-msg";
    msg.textContent = edit.message;
    host.append(msg);
  } else {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "ref-update";
    btn.textContent = edit.message;
    btn.addEventListener("mousedown", (event) => {
      event.preventDefault();
      const current = host._edit;
      if (!current) return;
      applyDefinition(view, current);
      refBase = null;
      refDismissed = false;
      closeRefPrompt();
      view.focus();
    });
    host.append(btn);
  }
  const dismiss = document.createElement("button");
  dismiss.type = "button";
  dismiss.className = "ref-dismiss";
  dismiss.textContent = "Dismiss";
  dismiss.addEventListener("mousedown", (event) => {
    event.preventDefault();
    refDismissed = true;
    closeRefPrompt();
  });
  host.append(dismiss);
  document.querySelector("[data-editor]").append(host);
  placeRefPrompt(view, host);
  refPrompt = host;
}

// A definition's name changed. Keep the offer alive across each letter.
function noteDefinitionEdit(view, before, after) {
  if (!calc || applyingRename || renamePop) return;
  const continued = refBase != null;
  const base = refBase ?? before;
  let edit;
  try {
    edit = JSON.parse(definitionChange(base, after));
  } catch {
    return;
  }
  if (edit) {
    if (!continued) refDismissed = false;
    refBase = base;
    if (refDismissed) closeRefPrompt();
    else showRefPrompt(view, withForeign(edit));
    return;
  }
  const fresh = continued && JSON.parse(definitionChange(before, after));
  if (fresh) {
    refDismissed = false;
    refBase = before;
    showRefPrompt(view, withForeign(fresh));
    return;
  }
  refBase = null;
  refDismissed = false;
  closeRefPrompt();
}

let renameMenu = null;
function closeRenameMenu() {
  renameMenu?.remove();
  renameMenu = null;
}

function showRenameMenu(view, x, y, utf16) {
  closeRenameMenu();
  const menu = document.createElement("div");
  menu.className = "rename-menu";
  menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - 180))}px`;
  menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - 56))}px`;
  const item = document.createElement("button");
  item.type = "button";
  const label = document.createElement("span");
  label.textContent = "Rename variable";
  const keys = document.createElement("kbd");
  keys.textContent = "F2";
  item.append(label, keys);
  item.addEventListener("mousedown", (event) => {
    event.preventDefault();
    event.stopPropagation();
    closeRenameMenu();
    openRename(view, utf16);
  });
  menu.append(item);
  document.body.append(menu);
  renameMenu = menu;
  view.dispatch({});
}

// The Rename button in the top bar, shown on a phone while the caret is on a name.
function syncRenameButton() {
  const button = document.querySelector(".rename-bar");
  if (!button) return;
  if (!calc) {
    button.hidden = true;
    return;
  }
  let found = null;
  try {
    found = JSON.parse(bindingAt(view.state.doc.toString(), view.state.selection.main.head));
  } catch {
    found = null;
  }
  button.hidden = !found;
}

function renameAtCaret() {
  if (!openRename(view, view.state.selection.main.head)) {
    toast("Put the cursor on a variable name.");
  }
}

// A finger held on a name opens the rename field. A mouse right-click opens the menu.
// contextmenu is the long-press on some phones; the timer covers the ones that never fire it.
const LONG_PRESS_MS = 550;
let pressOpenedAt = -Infinity;

function armRenamePress(view) {
  const dom = view.contentDOM;
  let point = null;
  let pressTimer = 0;
  const stop = () => {
    clearTimeout(pressTimer);
    pressTimer = 0;
    point = null;
  };
  dom.addEventListener(
    "touchstart",
    (event) => {
      if (event.touches.length !== 1) {
        stop();
        return;
      }
      const touch = event.touches[0];
      const pos = view.posAtCoords({ x: touch.clientX, y: touch.clientY });
      stop();
      if (pos == null || !calc) return;
      let found = null;
      try {
        found = JSON.parse(bindingAt(view.state.doc.toString(), pos));
      } catch {
        return;
      }
      if (!found) return;
      point = { x: touch.clientX, y: touch.clientY, pos };
      pressTimer = setTimeout(() => {
        pressTimer = 0;
        const held = point;
        point = null;
        if (held && openRename(view, held.pos)) pressOpenedAt = performance.now();
      }, LONG_PRESS_MS);
    },
    { passive: true },
  );
  dom.addEventListener(
    "touchmove",
    (event) => {
      if (!point || !event.touches[0]) return;
      const touch = event.touches[0];
      if (Math.hypot(touch.clientX - point.x, touch.clientY - point.y) > 12) stop();
    },
    { passive: true },
  );
  dom.addEventListener(
    "touchend",
    (event) => {
      const justOpened = performance.now() - pressOpenedAt < 400;
      stop();
      if (justOpened) event.preventDefault();
    },
    { passive: false },
  );
  dom.addEventListener("touchcancel", stop);
  view.dom.addEventListener("contextmenu", (event) => {
    if (!calc) return;
    if (performance.now() - pressOpenedAt < 700) {
      event.preventDefault();
      return;
    }
    const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
    if (pos == null) return;
    let found = null;
    try {
      found = JSON.parse(bindingAt(view.state.doc.toString(), pos));
    } catch {
      return;
    }
    if (!found) return;
    event.preventDefault();
    if (point) {
      stop();
      if (openRename(view, pos)) pressOpenedAt = performance.now();
      return;
    }
    showRenameMenu(view, event.clientX, event.clientY, pos);
  });
  document.addEventListener("mousedown", (event) => {
    if (renameMenu && !renameMenu.contains(event.target)) closeRenameMenu();
  });
}

// As in the desktop app: Tab accepts a suggestion. Ctrl+Space opens the list
// and then Enter accepts it. Otherwise Enter is a new line.
const editorKeys = [
  { key: "Tab", run: acceptCompletion },
  { key: "ArrowDown", run: moveCompletionSelection(true) },
  { key: "ArrowUp", run: moveCompletionSelection(false) },
  {
    key: "Escape",
    run(view) {
      explicitCompletion = false;
      if (closeCompletion(view)) return true;
      if (renamePop) {
        closeRename();
        return true;
      }
      if (refPrompt) {
        refDismissed = true;
        closeRefPrompt();
        return true;
      }
      return false;
    },
  },
  {
    key: "Ctrl-Space",
    run(view) {
      armingExplicit = true;
      const opened = startCompletion(view);
      armingExplicit = false;
      explicitCompletion = completionOpen(view.state);
      return opened;
    },
  },
  {
    key: "Enter",
    run(view) {
      if (!explicitCompletion || !completionOpen(view.state)) return false;
      explicitCompletion = false;
      return acceptCompletion(view);
    },
  },
  {
    key: "Mod-z",
    run(view) {
      if (crossUndo && crossUndo.beforeText === crossUndo.afterText && view.state.doc.toString() === crossUndo.beforeText) {
        restoreCrossUndo();
        return true;
      }
      return false;
    },
  },
  { key: "Mod-Shift-s", run: () => (action("copy"), true) },
  { key: "Mod-Shift-m", run: () => (action("markdown"), true) },
  {
    key: "F2",
    run(view) {
      return openRename(view, view.state.selection.main.head);
    },
  },
];

// Set while a phone keyboard's composition is being copied into the document,
// so that copy is not itself treated as a definition rename.
let committingTyped = false;
let switchingPage = false;

const pageFindEffect = StateEffect.define();
function pageMatches(doc, query) {
  if (!query) return [];
  const escaped = query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return Array.from(doc.matchAll(new RegExp(escaped, "giu")), m => ({ from: m.index, to: m.index + m[0].length }));
}
function pageFindState(doc, query, index = 0) {
  const matches = query ? pageMatches(doc.toString(), query) : [];
  index = Math.min(index, Math.max(0, matches.length - 1));
  const deco = Decoration.set(matches.map((m, i) => Decoration.mark({ class: i === index ? "page-match page-match-current" : "page-match" }).range(m.from, m.to)));
  return { query, index, matches, deco };
}
const pageFindField = StateField.define({
  create(state) { return pageFindState(state.doc, ""); },
  update(value, tr) {
    const effect = tr.effects.find(e => e.is(pageFindEffect));
    if (effect) return pageFindState(tr.state.doc, effect.value.query, effect.value.index);
    return tr.docChanged ? pageFindState(tr.state.doc, value.query, value.index) : value;
  },
  provide: field => EditorView.decorations.from(field, value => value.deco),
});
const pageFindBar = document.querySelector('[data-page-find]');
const pageFindInput = document.querySelector('[data-page-find-input]');
function paintPageFind(state) {
  const result = state.field(pageFindField);
  const count = result.matches.length;
  document.querySelector('[data-page-find-count]').textContent = !result.query ? "" : count ? `${result.index + 1} / ${count}` : "No matches";
  for (const button of pageFindBar.querySelectorAll('[data-find-step]')) button.disabled = !count;
}
function revealPageMatch() {
  const result = view.state.field(pageFindField);
  const match = result.matches[result.index];
  if (match) view.dispatch({ effects: EditorView.scrollIntoView(match.from, { y: "center" }) });
}
function openPageFind() {
  if (el.gate && !el.gate.hidden) return;
  if (preview) return;
  closePagePreview();
  closeSideMenus();
  setDrawer(false);
  pageFindBar.hidden = false;
  view.dispatch({ effects: pageFindEffect.of({ query: pageFindInput.value, index: 0 }) });
  pageFindInput.focus();
  pageFindInput.select();
  revealPageMatch();
}
function closePageFind() {
  pageFindBar.hidden = true;
  view.dispatch({ effects: pageFindEffect.of({ query: "", index: 0 }) });
  view.focus();
}
function stepPageFind(backwards) {
  const result = view.state.field(pageFindField);
  if (!result.matches.length) return;
  const index = (result.index + (backwards ? -1 : 1) + result.matches.length) % result.matches.length;
  view.dispatch({ effects: pageFindEffect.of({ query: result.query, index }) });
  revealPageMatch();
}
pageFindInput.addEventListener('input', () => {
  view.dispatch({ effects: pageFindEffect.of({ query: pageFindInput.value, index: 0 }) });
  revealPageMatch();
});
pageFindInput.addEventListener('keydown', event => {
  if (event.key === 'Enter') {
    event.preventDefault(); event.stopPropagation(); stepPageFind(event.shiftKey);
  }
});
pageFindBar.querySelector('[data-find-close]').addEventListener('click', closePageFind);
for (const button of pageFindBar.querySelectorAll('[data-find-step]')) button.addEventListener('click', () => stepPageFind(button.dataset.findStep === 'previous'));

const editorExtensions = [
  pageFindField,
  undoHistory(),
  Prec.highest(keymap.of(editorKeys)),
  keymap.of([...defaultKeymap, ...historyKeymap]),
  EditorView.domEventHandlers({
    click(event, view) {
      if (!calc) return false;
      const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
      if (pos == null) return false;
      let ref = null;
      try {
        ref = JSON.parse(pageRefAt(view.state.doc.toString(), pos));
      } catch {
        return false;
      }
      if (!ref) return false;
      openHandle(ref.handle);
      return false;
    },
  }),
  EditorView.lineWrapping,
  EditorView.decorations.compute(["selection", "doc"], state => {
    const line = state.doc.lineAt(state.selection.main.head);
    return Decoration.set([Decoration.line({ class: "math-active" }).range(line.from)]);
  }),
  syntaxField,
  sheetField,
  autocompletion({ override: [completions], defaultKeymap: false, icons: false }),
  hoverTooltip(hoverSource, {
    hoverTime: 250,
    hideOn(tr) {
      return tr.docChanged || completionOpen(tr.state) || hoverBlocked();
    },
  }),
  EditorView.updateListener.of((update) => {
    if (!pageFindBar.hidden && update.startState.field(pageFindField) !== update.state.field(pageFindField)) {
      paintPageFind(update.state);
    }
    if (el.page.classList.contains("kb-up") &&
        (update.focusChanged || update.selectionSet || update.startState.field(sheetField) !== update.state.field(sheetField))) {
      paintLineTools(update.state);
    }
    // A doc change has to recalculate even when the completion check throws.
    // completionStatus wants the state; passing the view throws, which used to
    // skip this and leave the new line blank and the lines below it dimmed.
    if (update.docChanged) {
      try {
        noteCrossUndo(update);
        if (!committingTyped && !switchingPage && !remoteEdit) {
          noteDefinitionEdit(update.view, update.startState.doc.toString(), update.state.doc.toString());
        }
      } catch {
        // The rename offer can fail. The typed line still has to be kept.
      }
      if (remoteEdit) onRemoteInput();
      else onInput();
    }
    if (update.docChanged || update.selectionSet) syncRenameButton();
    if (!armingExplicit && !completionOpen(update.state)) explicitCompletion = false;
  }),
  EditorView.contentAttributes.of({
    spellcheck: "false",
    autocapitalize: "off",
    autocorrect: "off",
    autocomplete: "off",
    // The scroller is not a tab stop. The page itself is, so a keyboard can scroll it.
    tabindex: "0",
    "aria-label": "Page",
  }),
];

// completionStatus reads an EditorState. A throw means it isn't open, so
// Enter stays a newline.
function completionOpen(state) {
  try {
    return completionStatus(state) === "active";
  } catch {
    return false;
  }
}

const view = new EditorView({ state: EditorState.create({ doc: "", extensions: editorExtensions }) });

function noteHeading() {
  const first = view.state.doc.line(1).text;
  el.title.classList.toggle("in-page", !el.editor.hidden && /^#\s/.test(first) &&
    title(first) === el.title.textContent && view.scrollDOM.scrollTop < 1);
}

view.scrollDOM.addEventListener("scroll", noteHeading, { passive: true });

const lineTools = $("[data-line-tools]");
const lineCopy = $("[data-line-copy]");
const lineNumber = $("[data-line-number]");
const lineSteps = $$("[data-line-step]");

function paintLineTools(state) {
  const line = state.doc.lineAt(state.selection.main.head);
  const answer = state.field(sheetField).answers[line.number - 1];
  const display = answer?.stale ? "" : answer?.display || "";
  lineSteps[0].disabled = line.number === 1;
  lineSteps[1].disabled = line.number === state.doc.lines;
  const label = `Line ${line.number}`;
  if (lineNumber.textContent !== label) lineNumber.textContent = label;
  if (lineCopy.firstElementChild.textContent === display) return;
  lineCopy.hidden = !display;
  lineCopy.firstElementChild.textContent = display;
  lineCopy.setAttribute("aria-label", `Copy answer: ${display}`);
}

lineTools.addEventListener("pointerdown", event => event.preventDefault());
for (const button of lineSteps) {
  button.addEventListener("click", () => {
    const { doc, selection } = view.state;
    const n = doc.lineAt(selection.main.head).number + Number(button.dataset.lineStep);
    if (n < 1 || n > doc.lines) return;
    view.dispatch({ selection: { anchor: doc.line(n).to }, scrollIntoView: true });
    view.focus();
  });
}
lineCopy.addEventListener("click", () => {
  if (!lineCopy.hidden) copyAnswer(lineCopy, lineCopy.firstElementChild.textContent);
});
$("[data-line-done]").addEventListener("click", () => document.activeElement?.blur());

// An iPhone keyboard can show composition or an autocorrect in the DOM before
// that text is in the document. Once the editor's own update has had a turn,
// if the DOM is still ahead, commit it so the answer column sees it.
function plainTyped(text) {
  return text.replace(/\u200b/g, "").replace(/[\u00a0\u2007\u202f\u2008\u2009\u200a\u2018\u2019\u201a\u201b\u201c\u201d\u201e\u201f\u2010\u2011\u2012\u2013\u2014\u2212\ufeff]/g, (ch) => {
    if ("\u2018\u2019\u201a\u201b".includes(ch)) return "'";
    if ("\u201c\u201d\u201e\u201f".includes(ch)) return '"';
    if ("\u2010\u2011\u2012\u2013\u2014\u2212".includes(ch)) return "-";
    if (ch === "\ufeff") return "";
    return " ";
  });
}
// The answer widget sits in the line. Reading textContent would copy "100" back
// into the page as more math.
function lineSource(el) {
  let text = "";
  const walk = (node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      text += node.nodeValue;
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const cls = node.classList;
    if (cls.contains("res") || cls.contains("cm-widget") || cls.contains("cm-widgetBuffer")) return;
    if (node.contentEditable === "false") return;
    for (const child of node.childNodes) walk(child);
  };
  walk(el);
  return plainTyped(text);
}
let typedFrame = 0;
function commitTypedText() {
  if (committingTyped || !view.hasFocus || view.composing) return;
  const sel = document.getSelection();
  if (!sel?.isCollapsed || !sel.anchorNode) return;
  const node = sel.anchorNode;
  const row = (node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement)?.closest(".cm-line");
  if (row?.parentElement !== view.contentDOM) return;
  const line = view.state.doc.lineAt(view.state.selection.main.head);
  if (view.posAtDOM(row, 0) !== line.from ||
      !view.visibleRanges.some(range => range.from <= line.from && range.to >= line.to)) return;
  const dom = lineSource(row);
  if (dom === line.text) return;
  const range = document.createRange();
  range.setStart(row, 0);
  range.setEnd(node, sel.anchorOffset);
  const caret = Math.min(dom.length, plainTyped(range.toString()).length);
  committingTyped = true;
  try {
    view.dispatch({
      changes: { from: line.from, to: line.to, insert: dom },
      selection: { anchor: line.from + caret },
    });
  } finally {
    committingTyped = false;
  }
}
function scheduleTypedCommit() {
  cancelAnimationFrame(typedFrame);
  typedFrame = requestAnimationFrame(() => {
    typedFrame = 0;
    commitTypedText();
  });
}
for (const type of ["input", "compositionupdate", "compositionend", "beforeinput"]) {
  view.contentDOM.addEventListener(type, scheduleTypedCommit);
}
armRenamePress(view);

// The calculation runs in a worker (worker.js), so the page never waits on it. The
// page sends each new text; the worker works on the newest, in slices, and sends
// answers back as it goes (a long page fills in from the top). Copies are worked out
// there too, never on the page while there's a worker. One that stops answering for
// HANG_MS (it can't be interrupted mid-line) is replaced and given everything again.
// Without workers, the page calculates itself.
const HANG_MS = 5000;
let worker = null;
let engineModule;
let ratesJson = null;
let seq = 0;
let latest = null; // the newest { seq, sheet, text } sent
let answered = 0; // the seq of the newest text fully answered
let heardAt = 0; // when the worker last said anything
const copies = new Map(); // seq -> { sheet, text, resolve }, copies on their way

function scriptURL(url) {
  const make = globalThis.omacusScriptURL;
  return typeof make === "function" ? make(url) : url;
}

function startWorker() {
  worker?.terminate();
  try {
    worker = new Worker(scriptURL(WORKER), { type: "module" });
  } catch {
    worker = null;
    return;
  }
  heardAt = performance.now();
  worker.onmessage = (e) => onWorker(e.data);
  worker.onerror = () => {
    // A worker that can't start (an old browser without module workers): calculate here.
    worker?.terminate();
    worker = null;
    for (const c of copies.values()) c.resolve(pageLayout(c));
    copies.clear();
    evaluate();
  };
  try {
    worker.postMessage({ type: "init", wasm: engineModule, rates: ratesJson });
  } catch {
    worker.postMessage({ type: "init", wasm: WASM, rates: ratesJson });
  }
  // Messages wait in the worker until its engine is ready.
  if (latest && answered < latest.seq) worker.postMessage({ type: "sheet", ...latest });
  for (const [id, c] of copies) {
    worker.postMessage({ type: "copy", seq: id, sheet: c.sheet, handle: c.handle, text: c.text, pages: c.pages });
  }
}

function onWorker(m) {
  heardAt = performance.now();
  if (m.type === "sheet") {
    if (evaluationQueued || m.seq !== latest?.seq || m.seq <= answered || m.sheet !== (state.active ?? "")) return;
    if (m.done) answered = m.seq;
    show(m.results, m.text, m.done);
  } else if (m.type === "copy") {
    copies.get(m.seq)?.resolve(m.results);
    copies.delete(m.seq);
  } else if (m.type === "error") {
    console.error("Omacus worker:", m.message);
  }
}

// A worker with work outstanding that has gone quiet is replaced.
setInterval(() => {
  const waiting = copies.size || (latest && answered < latest.seq);
  if (worker && waiting && performance.now() - heardAt > HANG_MS) startWorker();
}, 1000);

// Answers worked out for `text` (all, or the first lines' so far), lined up with what
// the editor shows now; lines without one yet keep the answer they show, dimmed.
function show(answers, text, done) {
  const now = view.state.doc.toString();
  const shown = view.state.field(sheetField).answers;
  results = done && text === now ? answers : realign(text, answers, now, shown);
  resultsText = now;
  resultsExact = done && text === now;
  view.dispatch({ effects: setResults.of(results) });
  if (pagePreviewOpen) refreshPagePreview();
}

function calculation(text) {
  return { sheet: state.active ?? "", handle: currentHandle(), text, pages: text.includes("@") ? pageCatalog() : null };
}

function linksChanged({ pages, handle, text }) {
  if (!pages) return false;
  if (handle !== currentHandle()) return true;
  const next = pageCatalog();
  const same = (a, b) => a.length === b.length && a.every((page, i) =>
    page.id === b[i].id && page.handle === b[i].handle && page.text === b[i].text &&
    page.locked === b[i].locked && page.deleted === b[i].deleted);
  if (same(pages, next)) return false;
  const sources = new Map();
  for (const page of pages) {
    if (page.locked || page.deleted) continue;
    const key = page.handle.toLowerCase();
    if (!sources.has(key)) sources.set(key, []);
    sources.get(key).push(page.text);
  }
  const needed = new Set(referencedHandles(text));
  for (const key of needed) {
    for (const source of sources.get(key) || []) {
      if (!source.includes("@")) continue;
      for (const link of referencedHandles(source)) needed.add(link);
    }
  }
  const linked = page => needed.has(page.handle.toLowerCase());
  return !same(pages.filter(linked), next.filter(linked));
}

function refreshLinkedAnswers() {
  if (latest?.sheet === (state.active ?? "") && linksChanged(latest)) refreshAnswers();
}

function refreshAnswers() {
  const shown = view.state.field(sheetField).answers;
  if (shown.some(r => r && !r.stale)) {
    view.dispatch({ effects: setResults.of(shown.map(r => r && { ...r, stale: true })) });
  }
  evaluate();
}

let evaluationQueued = false;
function evaluate() {
  resultsExact = false;
  if (pagePreviewOpen) refreshPagePreview();
  if (evaluationQueued) return;
  evaluationQueued = true;
  const run = () => {
    evaluationQueued = false;
    const text = view.state.doc.toString();
    latest = { seq: ++seq, ...calculation(text) };
    if (worker) {
      worker.postMessage({ type: "sheet", ...latest });
    } else if (calc) {
      show(JSON.parse(pageLayout(latest)), text, true);
    }
  };
  if (worker) queueMicrotask(run);
  else requestAnimationFrame(run);
}

// The sheet with its answers, for the clipboard: the answers on screen when they're
// all fresh for this exact text, otherwise worked out (in the worker, if there is one).
function laidOut(text, markdown) {
  const lay = (json) => layoutAnswers(text, json, markdown);
  if (resultsExact && resultsText === text) return Promise.resolve(lay(JSON.stringify(results)));
  const job = calculation(text);
  if (!worker) return Promise.resolve(lay(pageLayout(job)));
  const id = ++seq;
  const rates = ratesJson;
  worker.postMessage({ type: "copy", seq: id, ...job });
  return new Promise(resolve => copies.set(id, { ...job, resolve })).then(json => {
    if (job.sheet === (state.active ?? "") && text === editingText() && (rates !== ratesJson || linksChanged(job))) {
      return laidOut(text, markdown);
    }
    return lay(json);
  });
}

// Without a worker: the answers worked out here.
function pageLayout({ sheet, handle, text, pages }) {
  if (!pages) return calc.evaluateSheet(sheet, text);
  return calc.evaluateSheetWith(sheet, handle, text, JSON.stringify(pages));
}

function definedVars(text) {
  if (engineReady) return new Set(JSON.parse(variables(text)));
  const vars = new Set();
  for (const l of text.split("\n")) {
    const m = l.match(/^\s*([A-Za-z_]\w*)\s*=[^=]/);
    if (m) vars.add(m[1]);
  }
  return vars;
}

// Light styling for edit mode: a heading is larger, **bold** and *italic* show,
// and a mid-line # (or //) is a comment. Offsets are UTF-16, like the editor.
function lineSpans(line, vars) {
  const marks = marksFor(line);
  const cls = new Array(line.length).fill("");
  const paint = (from, to, name) => {
    for (let i = Math.max(0, from); i < Math.min(line.length, to); i++) cls[i] = name;
  };
  const add = (from, to, name) => {
    for (let i = Math.max(0, from); i < Math.min(line.length, to); i++) {
      if (cls[i] && cls[i] !== "t-com") cls[i] += " " + name;
      else if (!cls[i]) cls[i] = name;
    }
  };
  if (marks.heading) paint(0, line.length, `t-h${marks.heading}`);
  else {
    const code = line.slice(0, marks.comment ?? line.length);
    for (const [from, to, name] of tokens(code, vars, marks.define)) {
      paint(from, to, name);
    }
    for (const [from, to, name] of pageRefSpans(code)) paint(from, to, name);
  }
  if (marks.comment != null) paint(marks.comment, line.length, "t-com");
  for (const [from, to] of marks.bold) add(from, to, "t-bold");
  for (const [from, to] of marks.italic) add(from, to, "t-em");
  for (const [from, to] of marks.markers) paint(from, to, "t-com");
  const out = [];
  let i = 0;
  while (i < line.length) {
    const name = cls[i];
    let j = i + 1;
    while (j < line.length && cls[j] === name) j++;
    if (name) out.push([i, j, name]);
    i = j;
  }
  return out;
}

function marksFor(line) {
  if (engineReady) return JSON.parse(pageMarks(line));
  const comment = line.indexOf("//");
  const heading = /^(#{1,6})(?:\s|$)/.exec(line);
  return {
    heading: heading ? Math.min(6, heading[1].length) : null,
    comment: comment >= 0 ? comment : null,
    bold: [],
    italic: [],
    markers: [],
  };
}

const kindCache = new Map();
function isKeywordOrUnit(word) {
  const key = word.toLowerCase();
  if (kindCache.has(key)) return kindCache.get(key);
  const yes = engineReady ? wordKind(word) !== "" : KEYWORDS.has(key);
  kindCache.set(key, yes);
  return yes;
}

// The same colours as the desktop app, as [from, to, class] spans.
// `@handle` is its own colour. A bare `@name` with no dot is left alone so it
// can later be a person mention. `mail@trip.total` is not a reference.
function pageRefSpans(line) {
  const spans = [];
  let quoted = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === '"') {
      quoted = !quoted;
      continue;
    }
    if (quoted || ch !== "@") continue;
    if (i > 0 && /[A-Za-z0-9_]/.test(line[i - 1])) continue;
    const match = /^@([A-Za-z][A-Za-z0-9]*)\.([A-Za-z_][A-Za-z0-9_]*)/.exec(line.slice(i));
    if (!match) continue;
    const handleEnd = i + 1 + match[1].length;
    spans.push([i, handleEnd, "t-ref"]);
    const nameAt = handleEnd + 1;
    spans.push([nameAt, nameAt + match[2].length, "t-var"]);
    i = nameAt + match[2].length - 1;
  }
  return spans;
}

function tokens(line, vars, define) {
  const out = [];
  const code = line;
  let at = 0;
  const label = code.match(/^(\s*[A-Za-z][A-Za-z0-9 '\-_&/]*:)(?= )/);
  if (label) {
    out.push([0, label[1].length, "t-label"]);
    at = label[1].length;
  }
  const re = /("[^"]*"?)|(\d[\w.,]*)|([A-Za-z_]\w*)|([$£€¥₹₩₽₺%#])|(\s+)|(.)/gu;
  re.lastIndex = at;
  let m;
  while ((m = re.exec(code))) {
    const [tok, str, num, word, sym, ws] = m;
    const span = (cls) => out.push([m.index, m.index + tok.length, cls]);
    if (str) span("t-com");
    else if (num || sym) span("t-num");
    else if (word) {
      const defined = define && m.index === define[0];
      const cls = defined ? "t-def" : vars.has(word) ? "t-var" : isKeywordOrUnit(word) ? "t-kw" : "";
      if (cls) span(cls);
    } else if (!ws) span("t-op");
  }
  return out.sort((x, y) => x[0] - y[0]);
}

// ---------------------------------------------------------------------------------
// Share links: "#v1." then the sheet, deflated and base64url-encoded, by the engine
// (the desktop app makes and reads exactly the same links).

function sharePageUrl(payload) {
  return `https://app.omacus.com#${payload}`;
}

const draftKey = PREFIX + "shared-draft";

function dirtyShared() {
  return state.shared && state.shared.text !== state.shared.original;
}

function warnDraft(event) {
  event.preventDefault();
  event.returnValue = true;
}

function rememberSharedDraft() {
  if (EMBED) return;
  try {
    if (dirtyShared()) {
      const { text, original } = state.shared;
      sessionStorage.setItem(draftKey, JSON.stringify({ text, original }));
    } else sessionStorage.removeItem(draftKey);
    removeEventListener("beforeunload", warnDraft);
  } catch {
    if (dirtyShared()) {
      addEventListener("beforeunload", warnDraft);
      toast("Can’t keep this draft through reload. Save a copy first.");
    }
  }
}

function forgetSharedDraft() {
  removeEventListener("beforeunload", warnDraft);
  try { sessionStorage.removeItem(draftKey); } catch {}
}

function refreshSources() {
  if (state.active !== "shared" || !state.shared) return;
  const button = $("[data-sources]");
  button.hidden = !referencedHandles(state.shared.text).length;
  button.textContent = state.shared.allowed?.size ? "Local sources…" : "Sources disconnected…";
}

let sourceReview;
function reviewSources(mode) {
  const text = editingText();
  const { names, allowed, missing } = linkedSources(text, pageCatalog(null));
  if (!names) return false;
  const desktop = mode === "desktop";
  const connect = mode === "connect";
  sourceReview = { page: state.active, text, names, ids: JSON.stringify([...allowed]) };
  const detail = desktop ? "The desktop app may use different pages with these handles."
    : connect ? "Use the matching pages below in this tab? This link didn’t include them. They may be unrelated."
      : "Saving connects formulas to pages with matching handles, now and in the future. They may be unrelated.";
  el.confirmText.textContent = `“${heading(text)}” · ${detail}\n\n${names}\n\n${missing ? "Some answers may be missing. " : ""}Different pages can change answers.`;
  el.confirm.dataset.mode = mode;
  confirmButton(desktop ? "Open in Omacus" : connect ? "Use local pages" : "Save a copy", false);
  $("[data-confirm-yes]").disabled = connect && !allowed.size;
  el.confirm.hidden = false;
  $("[data-confirm-no]").focus();
  return true;
}

function acceptSources(mode) {
  const text = editingText();
  const { names, allowed } = linkedSources(text, pageCatalog(null));
  if (sourceReview?.page !== state.active || sourceReview.text !== text || sourceReview.names !== names || sourceReview.ids !== JSON.stringify([...allowed])) {
    toast("The page or its sources changed. Review them again.");
    return;
  }
  sourceReview = null;
  if (mode === "desktop") return openInApp();
  if (state.active !== "shared") return;
  if (mode === "connect") {
    state.shared.allowed = allowed;
    refreshSources();
    refreshAnswers();
    $("[data-sources]").focus();
  } else saveShared();
}

$("[data-sources]").addEventListener("click", () => reviewSources("connect"));

async function openShared() {
  if (captureSyncLink()) {
    if (typeof globalThis.omacusOpenSyncLink === "function") await globalThis.omacusOpenSyncLink();
    return "sync";
  }
  const fragment = location.hash.slice(1);
  if (!EMBED && !pagesReady) {
    try {
      const draft = JSON.parse(sessionStorage.getItem(draftKey));
      if (typeof draft?.text === "string" && typeof draft.original === "string") {
        state.shared = { text: draft.text, original: draft.original };
        state.active = "shared";
        showSheet();
      }
    } catch {}
  }
  if (!fragment) return;
  if (dirtyShared()) {
    history.replaceState(null, "", location.pathname + location.search);
    return toast("Save or discard your shared draft, then open the link again.");
  }
  let hash;
  try {
    hash = decodeURIComponent(fragment);
  } catch {
    // A damaged link must not stop startup before the saved page is shown.
    history.replaceState(null, "", location.pathname + location.search);
    return toast("That link couldn't be opened: it may be cut off or damaged.");
  }
  const text = shareDecode(hash);
  history.replaceState(null, "", location.pathname + location.search);
  if (text === undefined) return toast("That link couldn't be opened: it may be cut off or damaged.");
  // Already saved? Open that copy instead of a duplicate.
  const same = !referencedHandles(text).length && state.order.find((id) => state.texts.get(id) === text);
  if (same) {
    state.shared = null;
    select(same);
    return toast("This page is already in your pages.");
  }
  state.shared = { text, original: text };
  state.active = "shared";
  showSheet();
}

// "Open in Omacus": hand the sheet to the desktop app through its omacus:// link.
// If nothing takes it (no app, or one older than 0.1.10), say where to get it.
function openInApp() {
  if (refuseConcealed()) return;
  const link = `omacus://open#${shareEncode(editingText())}`;
  let left = false;
  const away = () => (left = true);
  addEventListener("blur", away, { once: true });
  document.addEventListener("visibilitychange", away, { once: true });
  location.href = link;
  setTimeout(() => {
    removeEventListener("blur", away);
    if (!left) {
      toast(desktopMissing());
    }
  }, 1600);
}

let sharedCopyPending = false;

async function saveShared() {
  if (!state.shared) return;
  const id = addSheet(state.shared.text);
  if (!id) return;
  sharedCopyPending = true;
  state.shared = null;
  showSheet();
  try {
    await storeDrained();
    if (unconfirmed.has("page:" + id) || unconfirmed.has("index")) return;
    sharedCopyPending = false;
    rememberSharedDraft();
    toast("Saved to your pages.");
  } catch {}
}

// ---------------------------------------------------------------------------------
// Exchange rates: the same source as the desktop app, cached for 12 hours.

// Rates for both engines: the page's (for copies without a worker) and the worker's.
function setRates(json) {
  if (ratesJson === json) return true;
  if (!calc.setRates(json)) return false;
  ratesJson = json;
  worker?.postMessage({ type: "rates", rates: json });
  if (latest) refreshAnswers();
  return true;
}

// "fresh" hides the note. "stale" shows it: a refresh was due and did not succeed,
// so the cached rates (if any) are still what currency math uses.
function setRatesNote(state) {
  const note = $("[data-rates-note]");
  if (!note) return;
  note.dataset.ratesState = state;
  note.hidden = state !== "stale";
}

function useCachedRates() {
  let cached = null;
  try {
    cached = JSON.parse(store.get("rates") ?? "null");
  } catch {}
  const have = !!(cached?.rates && setRates(JSON.stringify(cached.rates)));
  const age = Number.isFinite(cached?.at) ? Date.now() - cached.at : Infinity;
  if (!have || age >= RATES_MAX_AGE) return false;
  setRatesNote("fresh");
  return true;
}

async function loadRates() {
  if (useCachedRates()) return;
  try {
    const res = await fetch(RATES_URL);
    if (!res.ok) throw new Error(String(res.status));
    const { rates } = await res.json();
    if (!rates || !setRates(JSON.stringify(rates))) throw new Error("no rates");
    store.set("rates", JSON.stringify({ at: Date.now(), rates }));
    setRatesNote("fresh");
  } catch {
    // A refresh was due and failed. Cached rates, when we have them, stay in use.
    setRatesNote("stale");
  }
}

// ---------------------------------------------------------------------------------
// Menu actions.

async function action(name) {
  if (preview && !["back-trash", "restore-trash", "purge-trash"].includes(name)) return;
  if (output && !["close-preview", "print-preview", "export-preview", "copy-output"].includes(name)) return;
  closeSideMenus();
  closeMenu();
  closeRowMenu();
  const text = editingText();
  if (name === "switch-page") {
    openSwitcher();
  } else if (name === "find-in-page") {
    openPageFind();
  } else if (name === "rename") {
    if (refuseConcealed()) return;
    renameAtCaret();
  } else if (name === "handle") {
    openHandleDialog();
  } else if (name === "copy" || name === "markdown") {
    if (refuseConcealed()) return;
    const copied = await copyLater(laidOut(text, name === "markdown"));
    const format = name === "markdown" ? "as a Markdown table" : "with answers";
    toast(copied ? `Copied “${heading(text)}” ${format}.` : "Couldn’t copy. Allow clipboard access and try again.");
  } else if (name === "preview" || name === "share") {
    togglePagePreview();
  } else if (name === "copy-output") {
    await copyOutput();
  } else if (name === "close-preview") {
    closePagePreview(true);
  } else if (name === "print-preview") {
    printPagePreview();
  } else if (name === "export-preview") {
    toast("In the print dialog, choose Save as PDF.");
    printPagePreview();
  } else if (name === "new") {
    flushSave();
    if (syncPlaces && sideScope === "all") {
      if (el.workspace.classList.contains("collapsed")) setSide(true);
      renderCreateChoices();
      createMenu.hidden = false;
      createToggle.setAttribute("aria-expanded", "true");
      createMenu.querySelector("button")?.focus();
      return;
    }
    createPage("", syncPlaces ? { parent: null, destination: sideScope } : {});
  } else if (name === "lock" || name === "lock-now") {
    const id = state.active;
    const choice = pageLockChoice(id);
    if (choice === "create") openLock("create-page", id);
    else if (choice === "relock") lockNow();
    else if (choice === "unlock") {
      showSheet();
      el.gatePassword?.focus();
    } else toast("Open a page to lock it.");
  } else if (name === "remove-lock") {
    if (state.active && state.active !== "shared") openLock("remove-page", state.active);
  } else if (name === "close-lock") {
    closeLock();
  } else if (name === "lock-submit") {
    submitLock();
  } else if (name === "gate-unlock") {
    submitGate();
  } else if (name === "new-folder") {
    addFolder(null);
  } else if (name === "move-folder") {
    if (state.active && state.active !== "shared" && pageIds(state.tree).includes(state.active)) openMoveTo([state.active]);
    else toast("Open a page to move it.");
  } else if (name === "close-switcher") {
    closeSwitcher();
  } else if (name === "delete") {
    deleteSheet();
  } else if (name === "ask-reset") {
    const confirmation = document.querySelector("[data-reset-confirmation]");
    confirmation.hidden = false;
    confirmation.querySelector('[data-action="cancel-reset"]').focus();
  } else if (name === "cancel-reset") {
    document.querySelector("[data-reset-confirmation]").hidden = true;
    document.querySelector('[data-action="ask-reset"]').focus();
  } else if (name === "reset-app") {
    const button = document.querySelector('[data-action="reset-app"]');
    if (button.disabled) return;
    button.disabled = true;
    try {
      await storeReset();
      forgetSharedDraft();
      location.replace(location.pathname);
    } catch {
      button.disabled = false;
      toast("Couldn't reset Omacus. Try again.");
    }
  } else if (name === "export") {
    exportZip();
  } else if (name === "import") {
    el.importInput.click();
  } else if (name === "save-shared") {
    if (!reviewSources("save-linked")) saveShared();
  } else if (name === "open-app") {
    if (!refuseConcealed() && !reviewSources("desktop")) openInApp();
  } else if (name === "install") {
    installPrompt?.prompt();
  } else if (name === "dismiss-install") {
    dismissInstall();
  } else if (name === "back-trash") {
    if (preview) backToTrash(preview.id);
  } else if (name === "restore-trash") {
    if (preview) restoreTrashed(preview.id);
  } else if (name === "purge-trash") {
    if (!preview || !el.confirm) return;
    const locked = isLock(preview.text);
    const name = locked ? LOCKED_PAGE : heading(preview.text);
    const context = locked ? "" : ` (${pageContext(preview.id)})`;
    el.confirmText.textContent = `Delete “${name}”${context} forever? This can't be undone.${foreverNote()}`;
    el.confirm.hidden = false;
    confirmButton("Delete forever", true);
    el.confirm.dataset.mode = "purge";
    el.confirm.dataset.id = preview.id;
  } else if (name === "collapse-side") {
    setSide(false);
  } else if (name === "expand-side") {
    setSide(true);
  } else if (name === "find-page") {
    if (pagesReady) openSwitcher();
  } else if (name === "turn-on-sync") {
    setDrawer(false);
    globalThis.omacusTurnOnSync?.();
  } else if (name === "device-waiting") {
    setDrawer(false);
    globalThis.omacusShowJoin?.();
  } else if (name === "settings") {
    openSettings();
  } else if (name === "about") {
    openSettings("about");
  } else if (name === "close-settings") {
    closeSettings();
  }
}

function deleteSheet() {
  if (state.active === "shared") {
    if (dirtyShared()) {
      el.confirmText.textContent = `Discard edits to “${pageLabel("shared")}”? This draft hasn’t been saved to your pages.`;
      el.confirm.dataset.mode = "discard";
      confirmButton("Discard edits", true);
      $("[data-save-draft]").hidden = false;
      el.confirm.hidden = false;
      $("[data-confirm-no]").focus();
      return;
    }
    state.shared = null;
    state.active = state.order[0] ?? addSheet("");
    return showSheet();
  }
  deletePage(state.active);
}

function deletePage(id) {
  if (!pageIds(state.tree).includes(id) || !el.confirm) return;
  el.confirmText.textContent = `Delete “${pageLabel(id)}”? You can restore it from Recently deleted.`;
  el.confirm.hidden = false;
  confirmButton("Delete", false);
  el.confirm.dataset.mode = "sheet";
  el.confirm.dataset.id = id;
}

function deleteFolder(id) {
  const folder = entryOf(state.tree, id);
  const ids = pageIds(folder.children);
  const original = layoutKey(folder);
  const reason = () => {
    if (coveringLock(state.tree, id) || folder.children.some(child => child.lock) || ids.some(pageProtected)) {
      return "This folder includes password protection. Delete is unavailable to keep those pages safe.";
    }
    if (ids.some(pid => syncSectionOf(pid) === "local")) return "Move device-only pages out of this folder first.";
    if (ids.length + loadTrash().length > TRASH_CAP) return "There isn’t room in Recently deleted. Remove the folder to keep its pages instead.";
    return "";
  };
  const blocked = reason();
  const note = ids.length ? `${ids.length} ${ids.length === 1 ? "page goes" : "pages go"} to Recently deleted. To keep the pages, choose Remove folder.`
    : "This folder has no pages.";
  itemDialog("Delete folder and pages?", id, [part("p", "", note)], {
    danger: true, save: blocked ? null : "Delete folder and pages",
    submit() {
      if (stamp(id) !== itemStamp || layoutKey(entryOf(state.tree, id)) !== original) return itemError(changedItem);
      if (reason()) return itemError(reason());
      commitDeleteFolder(id);
    },
  });
  if (blocked) itemError(blocked);
}

// The button that says yes. It is the danger button only when the delete
// cannot be undone.
function confirmButton(label, forever) {
  const yes = $("[data-confirm-yes]");
  if (!yes) return;
  $("[data-save-draft]").hidden = true;
  yes.disabled = false;
  yes.textContent = label;
  yes.classList.toggle("danger", forever);
  yes.classList.toggle("primary", !forever);
  $("[data-confirm-no]").focus();
}

function askEmptyTrash() {
  const count = scopedTrash().length;
  if (!count || !el.confirm) return;
  el.confirmText.textContent = (count === 1
    ? "Delete the 1 page in Recently deleted forever? This can't be undone."
    : `Delete all ${count} pages in Recently deleted forever? This can't be undone.`) + foreverNote();
  el.confirm.hidden = false;
  confirmButton("Delete forever", true);
  el.confirm.dataset.mode = "empty";
  el.confirm.dataset.id = "all";
  el.confirm.dataset.trashIds = JSON.stringify(scopedTrash().map(item => item.id));
}

function commitDelete() {
  const id = el.confirm?.dataset.id;
  if (!id) return;
  if (el.confirm.dataset.mode === "empty") {
    el.confirm.hidden = true;
    const confirmed = new Set(JSON.parse(el.confirm.dataset.trashIds || "[]"));
    const gone = scopedTrash().filter(item => confirmed.has(item.id) && !state.order.includes(item.id)).map(item => item.id);
    for (const id of gone) state.handles.delete(id);
    notePurged(gone);
    saveTrash(loadTrash().filter(item => !gone.includes(item.id)));
    saveIndex();
    store.set(TRASH_OPEN, "0");
    if (preview) clearPreview();
    renderDeleted();
    $(".deleted-head").focus();
    toast(scopedTrash().length ? "Deleted the selected pages." : "Recently deleted is empty.");
    return;
  }
  if (el.confirm.dataset.mode === "purge") {
    el.confirm.hidden = true;
    const items = loadTrash();
    const item = items.find((t) => t.id === id);
    if (!item || state.order.includes(id) || preview?.id !== id || preview.text !== item.text) return;
    saveTrash(items.filter((t) => t.id !== id));
    notePurged([id]);
    state.handles.delete(id);
    saveIndex();
    backToTrash();
    toast(`Deleted “${isLock(item.text) ? LOCKED_PAGE : heading(item.text)}” forever.`);
    return;
  }
  el.confirm.hidden = true;
  commitDeletePage(id);
}

function dropPlaceholder() {
  if (state.order.length === 1 && (state.texts.get(state.order[0]) ?? "") === "") {
    const blank = state.order[0];
    removeNode(state.tree, blank);
    state.texts.delete(blank);
    store.remove("page:" + blank);
    syncOrder();
  }
}

function commitDeletePage(id) {
  const text = state.texts.get(id);
  if (text == null) return;
  const label = isLock(text) ? LOCKED_PAGE : title(shownPlain(id) || text);
  forgetPage(id);
  const wasActive = state.active === id;
  const oldAt = state.order.indexOf(id);
  const taken = removeNode(state.tree, id);
  const parent = taken?.parent ?? null;
  const at = taken?.index ?? 0;
  const trash = loadTrash().filter((t) => t.id !== id);
  trash.unshift({ id, text, handle: state.handles.get(id) || "" });
  saveTrash(trash);
  const pending = flushSave();
  state.texts.delete(id);
  store.remove("page:" + id);
  store.remove("sheet:" + id);
  Promise.resolve(pending).then(() => dropDocPage(id));
  syncOrder();
  if (wasActive) {
    state.active = state.order[Math.min(Math.max(oldAt, 0), state.order.length - 1)] ?? null;
    if (!state.active) addSheet("");
  }
  saveIndex();
  showSheet();
  toast(`Deleted “${label}”.`, {
    label: "Undo",
    run() {
      const items = loadTrash();
      if (!items.some((item) => item.id === id)) return;
      dropPlaceholder();
      saveTrash(items.filter((t) => t.id !== id));
      state.texts.set(id, text);
      insertNode(state.tree, parent, at, { type: "page", id });
      syncOrder();
      saveSheet(id);
      state.active = id;
      saveIndex();
      showSheet();
      syncRestored(id);
    },
  });
  syncDeleted(id);
}

const FOLDER_DELETES = "folder-deletes";

function pendingFolderDeletes() {
  try {
    return JSON.parse(store.get(FOLDER_DELETES) || "{}") || {};
  } catch {
    return {};
  }
}

function acknowledgeFolderDeletes(sent) {
  const pending = pendingFolderDeletes();
  const acknowledged = Object.entries(sent).filter(([id, token]) => pending[id] === token);
  if (!acknowledged.length) return;
  for (const [id] of acknowledged) delete pending[id];
  if (Object.keys(pending).length) store.set(FOLDER_DELETES, JSON.stringify(pending));
  else store.remove(FOLDER_DELETES);
}

async function commitDeleteFolder(id) {
  if (itemBusy || applyingRemote) return itemError("Please try again when sync finishes.");
  const original = layoutKey(state.tree);
  const ids = pagesUnder(state.tree, id);
  const pages = ids.map(pid => ({ id: pid, text: state.texts.get(pid), handle: state.handles.get(pid) }));
  const previous = store.get(TRASH_KEY);
  const trash = JSON.stringify([...pages, ...loadTrash().filter(t => !ids.includes(t.id))]);
  itemBusy = true;
  el.item.inert = true;
  const ok = await store.set(TRASH_KEY, trash);
  itemBusy = false;
  el.item.inert = false;
  if (!ok || applyingRemote || original !== layoutKey(state.tree) || store.get(TRASH_KEY) !== trash ||
      pages.some(page => state.texts.get(page.id) !== page.text)) {
    if (store.get(TRASH_KEY) === trash) await store.set(TRASH_KEY, previous || "[]");
    return itemError(ok ? changedItem : saveFailed);
  }
  closeItem();
  const taken = removeNode(state.tree, id);
  const name = taken.node.name || "Folder";
  const deletedFolders = [id, ...folders(taken.node.children).map((folder) => folder.id)];
  const pendingDeletes = pendingFolderDeletes();
  for (const folder of deletedFolders) pendingDeletes[folder] = newId();
  store.set(FOLDER_DELETES, JSON.stringify(pendingDeletes));
  const pending = flushSave();
  for (const pid of ids) {
    forgetPage(pid);
    state.texts.delete(pid);
    store.remove("page:" + pid);
    store.remove("sheet:" + pid);
  }
  Promise.resolve(pending).then(() => {
    for (const pid of ids) dropDocPage(pid);
  });
  folderKeys.delete(id);
  const active = state.active;
  syncOrder();
  let placeholder;
  if (active !== "shared" && !state.order.includes(active)) {
    state.active = state.order[0] ?? null;
    if (!state.active) placeholder = addSheet("");
  }
  saveIndex();
  if (state.active !== active) showSheet();
  else renderSidebar({ keepPlace: true });
  const expected = layoutKey(state.tree);
  toast(`Deleted “${name}”.`, {
    label: "Undo",
    run() {
      if (layoutKey(state.tree) !== expected || pages.some(page => state.texts.has(page.id) ||
          !loadTrash().some(item => item.id === page.id && item.text === page.text))) {
        return toast("The pages changed. Nothing was undone.");
      }
      if (placeholder) dropPlaceholder();
      insertNode(state.tree, taken.parent, taken.index, taken.node);
      syncOrder();
      saveTrash(loadTrash().filter((t) => !ids.includes(t.id)));
      for (const page of pages) {
        state.texts.set(page.id, page.text);
        saveSheet(page.id);
      }
      acknowledgeFolderDeletes(Object.fromEntries(deletedFolders.map((folder) => [folder, pendingDeletes[folder]])));
      if (state.active !== "shared" && !state.order.includes(state.active)) state.active = active;
      saveIndex();
      if (state.active !== shownId) showSheet();
      else renderSidebar({ keepPlace: true });
      for (const page of pages) syncRestored(page.id);
    },
  });
  for (const page of pages) syncDeleted(page.id);
}

const phoneWidth = matchMedia("(max-width: 760px)");
const overlayWidth = matchMedia("(max-width: 903px)");

function setDrawer(open) {
  if (!overlayWidth.matches) return;
  if (open) el.page.classList.remove("instant-side-close");
  el.page.classList.toggle("drawer", open);
  applySide();
}

const SIDE_MIN = 168;
const SIDE_MAX = 480;

function setSide(open) {
  if (overlayWidth.matches) return setDrawer(open);
  store.set("side", open ? "1" : "0");
  applySide();
}

function applySide() {
  if (!el.workspace) return;
  if (!overlayWidth.matches) el.page.classList.remove("drawer");
  const open = overlayWidth.matches ? el.page.classList.contains("drawer") : store.get("side") !== "0";
  const toggle = $(".sheets-toggle");
  toggle.setAttribute("aria-expanded", String(open));
  toggle.setAttribute("aria-label", overlayWidth.matches ? "Pages" : open ? "Collapse sidebar" : "Expand sidebar");
  toggle.dataset.action = open ? "collapse-side" : "expand-side";
  $(".side-body").inert = !open;
  el.workspace.classList.toggle("collapsed", !open && !phoneWidth.matches);
  const width = Number(store.get("sidew"));
  if (width >= SIDE_MIN && width <= SIDE_MAX) {
    el.page.style.setProperty("--saved-side", `${width}px`);
  } else {
    el.page.style.removeProperty("--saved-side");
  }
}

phoneWidth.addEventListener("change", applySide);
overlayWidth.addEventListener("change", applySide);
applySide();

const resize = $("[data-resize]");
if (resize) {
  resize.addEventListener("pointerdown", (e) => {
    if (!el.workspace || el.workspace.classList.contains("collapsed")) return;
    if (overlayWidth.matches) return;
    e.preventDefault();
    const startX = e.clientX;
    const startW = el.workspace.getBoundingClientRect
      ? document.getElementById("side").getBoundingClientRect().width
      : SIDE_MIN;
    const move = (ev) => {
      const next = Math.min(SIDE_MAX, Math.max(SIDE_MIN, startW + ev.clientX - startX));
      el.page.style.setProperty("--saved-side", `${next}px`);
    };
    const up = (ev) => {
      resize.releasePointerCapture?.(ev.pointerId);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      const next = Math.round(document.getElementById("side").getBoundingClientRect().width);
      store.set("sidew", String(Math.min(SIDE_MAX, Math.max(SIDE_MIN, next))));
      applySide();
    };
    resize.setPointerCapture?.(e.pointerId);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  });
}

// ---------------------------------------------------------------------------------
// Folders: the same tree the desktop app stores. Drag reorders; Move to folder
// and Ctrl+J are the keyboard path, including on a phone.

function newFolderCommand(query) {
  const q = query.trim().toLowerCase();
  return (q.length >= 2 && "new folder".startsWith(q)) || (q.length >= 3 && "folder".startsWith(q));
}

function moveFolderCommand(query) {
  const q = query.trim().toLowerCase();
  return q.length >= 2 && "move to folder".startsWith(q);
}

function renameCommand(query) {
  const q = query.trim().toLowerCase();
  return q.length >= 2 && ("rename".startsWith(q) || "rename variable".startsWith(q));
}

let itemTarget = null;
let itemStamp = "";
let itemReturn = null;
let itemBusy = false;
const itemContent = $("[data-item-content]");
const itemActions = $("[data-item-actions]");
const changedItem = "The page or folder changed. Open its menu again.";
const saveFailed = "Couldn't save. Check this browser’s storage and try again.";

function pathTo(id, tree = state.tree) {
  const names = [];
  while (id) {
    const folder = entryOf(tree, id);
    if (folder?.type !== "folder") return "";
    names.unshift(folder.name);
    id = folderOf(tree, id);
  }
  return [syncPlaces?.vaultName || (syncPlaces ? "My pages" : "On this device"), ...names].join(" / ");
}

function itemInfo(id) {
  const node = entryOf(state.tree, id);
  if (!node) return null;
  const parent = folderOf(state.tree, id);
  const local = syncSectionOf(id) === "local";
  const path = local ? "On this device" : pathTo(parent);
  const name = entryName(node);
  const count = node.type === "folder" ? pageIds(node.children).length : null;
  const detail = count != null ? `${path} · ${count} ${count === 1 ? "page" : "pages"}`
    : pageConcealed(id) ? path : `${path} · @${state.handles.get(id)}`;
  return itemLabel(node.type, name, detail);
}

function stamp(id) {
  const node = entryOf(state.tree, id);
  if (!node) return "";
  const parent = folderOf(state.tree, id);
  const page = node.type === "page";
  return JSON.stringify([node.type, parent, pathTo(parent), entryName(node), syncSectionOf(id),
    page && state.handles.get(id), page ? pageLockChoice(id) : folderLockState(id)]);
}

function markTarget(id) {
  $(".side-row[data-target]")?.removeAttribute("data-target");
  itemTarget = id;
  itemStamp = id ? stamp(id) : "";
  const row = id && $(`.side-row[data-id="${CSS.escape(id)}"]`, el.sheets);
  if (row) row.dataset.target = "true";
  return row;
}

function checkItemTarget() {
  if (handleTarget && stamp(handleTarget.id) !== handleTarget.stamp) closeHandleDialog(false);
  if (!itemTarget || itemBusy || stamp(itemTarget) === itemStamp) return;
  closeRowMenu();
  closeItem();
  toast(changedItem);
}

function itemError(message) {
  const error = $("#item-error");
  error.textContent = message;
  error.hidden = !message;
  if (message) error.scrollIntoView({ block: "nearest" });
}

function closeItem() {
  if (!el.item.open) return;
  const id = itemTarget;
  el.item.close();
  el.item.hidden = true;
  itemContent.replaceChildren();
  itemActions.replaceChildren();
  markTarget(null);
  const trigger = id && $(`.side-row[data-id="${CSS.escape(id)}"] .row-more`, el.sheets);
  (trigger || itemReturn)?.focus({ preventScroll: true });
  itemReturn = null;
}

function itemDialog(title, id, content, { save, submit, back, danger } = {}) {
  closeRename();
  closeRowMenu();
  if (!el.item.open) {
    itemReturn = (id && $(`.side-row[data-id="${CSS.escape(id)}"] .row-more`, el.sheets)) ||
      (document.activeElement?.closest(".side") ? createToggle : document.activeElement);
  }
  markTarget(id);
  $("#item-title").textContent = title;
  itemContent.replaceChildren(...(id ? [itemInfo(id)] : []), ...content);
  itemError("");
  const cancel = command(back ? "Back" : "Cancel", back || closeItem, "btn small");
  itemActions.replaceChildren(cancel);
  if (save) itemActions.append(command(save, submit, "btn small " + (danger ? "danger" : "primary")));
  el.item.toggleAttribute("data-rename", !!$("[data-rename-input]", itemContent));
  el.item.hidden = false;
  if (!el.item.open) el.item.showModal();
  $(".item-body").scrollTop = 0;
  const first = $("input", itemContent) || (danger ? cancel : $("button:not(:disabled)", itemContent)) || cancel;
  first.focus({ preventScroll: true });
  if (first instanceof HTMLInputElement) first.select();
}

el.item.addEventListener("cancel", e => {
  e.preventDefault();
  if (!itemBusy) itemActions.firstElementChild.click();
});
el.item.addEventListener("keydown", e => {
  e.stopPropagation();
  if (e.isComposing || itemBusy) return;
  if (e.key === "Escape") {
    e.preventDefault();
    itemActions.firstElementChild.click();
  } else if (e.key === "Enter" && e.target.matches("[data-rename-input]")) {
    e.preventDefault();
    $(".primary", itemActions)?.click();
  } else if (e.key === "Tab") {
    const buttons = $$("input, select, button:not(:disabled)", el.item);
    if (e.target === (e.shiftKey ? buttons[0] : buttons.at(-1))) {
      e.preventDefault();
      (e.shiftKey ? buttons.at(-1) : buttons[0]).focus();
    }
  }
});

function nameField(text = "") {
  const field = part("input");
  field.type = "text";
  field.dataset.renameInput = "";
  field.autocomplete = "off";
  field.spellcheck = false;
  field.value = text;
  field.setAttribute("aria-describedby", "item-error");
  field.addEventListener("input", () => itemError(""));
  return field;
}

function validName(field, folder, parent, except) {
  const name = field.value.trim();
  if (!name) itemError(folder ? "Enter a folder name." : "Enter a page title.");
  else if (folder && nameTaken(state.tree, parent, name, except)) itemError("A folder here already has that name.");
  else if (!folder && heading("# " + name) !== name) itemError("Start the title without a # or /.");
  else return name;
  field.focus();
  return "";
}

function pageProtected(id) {
  return isLock(state.texts.get(id)) || !!coveringLock(state.tree, id);
}

function createPage(text, options) {
  flushSave();
  if (!addSheet(text, options)) return;
  showSheet();
  setDrawer(false);
  if (text) view.dispatch({ selection: { anchor: view.state.doc.length } });
  view.focus();
}

function newPageHere(id) {
  const field = nameField();
  itemDialog("New page", id, [part("label", "", "Page title", field)], {
    save: "Create page",
    submit() {
      const name = validName(field, false);
      if (!name) return;
      if (stamp(id) !== itemStamp) return itemError(changedItem);
      closeItem();
      createPage(`# ${name}\n`, { parent: id });
    },
  });
}

function renamePage(id) {
  if (pageConcealed(id)) return toast("Unlock this page first.");
  const original = shownPlain(id);
  const replace = pageTitleEdit(original, "").to > 0;
  const field = nameField(replace ? heading(original) : "");
  const preview = part("code", "item-accent");
  const update = () => preview.textContent = "# " + field.value.trim();
  update();
  field.addEventListener("input", update);
  const sample = part("div", "item-detail", part("small", "", replace ? "First line" : "Add a heading above the first line"), preview);
  if (!replace && original.trim()) sample.append(part("code", "", original.trimStart().split("\n", 1)[0]));
  itemDialog("Rename page", id, [
    part("label", "", "Page title", field), part("div", "item-group", sample),
    part("p", "", `Keeps @${state.handles.get(id)} and all variable names. To rename a variable, use F2 in the editor.`),
  ], {
    save: "Rename",
    async submit() {
      const name = validName(field, false);
      if (!name || itemBusy) return;
      if (stamp(id) !== itemStamp || shownPlain(id) !== original) return itemError(changedItem);
      const edit = pageTitleEdit(original, name);
      const next = original.slice(0, edit.from) + edit.insert + original.slice(edit.to);
      if (next === original) return closeItem();
      const stored = pageProtected(id) ? reseal(id, next) : next;
      if (!stored) return itemError("Unlock this page again before renaming it.");
      const before = state.texts.get(id);
      itemBusy = true;
      el.item.inert = true;
      state.texts.set(id, stored);
      const saved = await store.set("page:" + id, stored);
      itemBusy = false;
      el.item.inert = false;
      if (state.texts.get(id) !== stored) return itemError(changedItem);
      if (!saved) {
        state.texts.set(id, before);
        store.rollback("page:" + id, before);
        return itemError(saveFailed);
      }
      closeItem();
      if (isLock(stored) && keyFor(id)) plains.set(id, next);
      if (state.active === id && view.state.doc.toString() === original && !pageConcealed(id)) {
        applyingRename = true;
        view.dispatch({ changes: edit });
        applyingRename = false;
        flushSave();
      } else {
        editorStates.delete(id);
        saveSheet(id);
        refreshLinkedAnswers();
      }
      renderSidebar({ keepPlace: true });
    },
  });
}

function layoutKey(tree) {
  return JSON.stringify(tree, (key, value) => key === "collapsed" ? undefined : value);
}

async function saveLayout(tree, removed, restored) {
  if (applyingRemote || itemBusy) return false;
  const before = state.tree;
  const oldIndex = store.get("index");
  const oldDeletes = store.get(FOLDER_DELETES);
  const pending = pendingFolderDeletes();
  if (removed) pending[removed] = newId();
  if (restored) delete pending[restored];
  itemBusy = true;
  el.item.inert = true;
  const deletes = JSON.stringify(pending);
  const changed = removed || restored;
  const recorded = !changed || await store.set(FOLDER_DELETES, deletes);
  let ok = false;
  if (recorded && state.tree === before && !applyingRemote) {
    state.tree = tree;
    ok = await saveIndex(false);
    if (ok) noteSyncEdit();
    if (!ok && state.tree === tree) {
      state.tree = before;
      syncOrder();
      store.rollback("index", oldIndex);
      indexNoted = JSON.stringify([state.tree, [...state.handles]]);
    }
  }
  if (!ok && changed && store.get(FOLDER_DELETES) === deletes) {
    await store.set(FOLDER_DELETES, oldDeletes || "{}");
  }
  itemBusy = false;
  el.item.inert = false;
  return ok;
}

async function organize(tree, message, { created, removed, reveal } = {}) {
  const before = structuredClone(state.tree);
  const after = layoutKey(tree);
  if (!await saveLayout(tree, removed)) return itemError(saveFailed);
  closeItem();
  if (el.workspace.classList.contains("collapsed")) setSide(true);
  if (syncPlaces && sideScope === "local") chooseSideScope("vault");
  if (reveal) {
    sideSearch.value = "";
    sideCollapsed.vault = false;
  }
  renderSidebar({ keepPlace: true });
  if (reveal) $(`.side-row[data-id="${CSS.escape(reveal)}"]`, el.sheets)?.scrollIntoView({ block: "nearest" });
  toast(message, {
    label: "Undo",
    async run() {
      if (layoutKey(state.tree) !== after) return toast("The folders changed. Nothing was undone.");
      for (const folder of folders(before)) {
        const current = entryOf(state.tree, folder.id);
        if (current) entryOf(before, folder.id).collapsed = current.collapsed;
      }
      if (!await saveLayout(before, created, removed)) return toast(saveFailed);
      renderSidebar({ keepPlace: true });
    },
  }, 10000);
}

function openFolderRename(id) {
  const parent = folderOf(state.tree, id);
  const field = nameField(entryOf(state.tree, id).name);
  itemDialog("Rename folder", id, [
    part("label", "", "Folder name", field),
    part("p", "", "Only the folder name changes. Page titles and handles stay the same."),
  ], {
    save: "Rename",
    submit() {
      const name = validName(field, true, parent, id);
      if (!name) return;
      const tree = structuredClone(state.tree);
      if (stamp(id) !== itemStamp || !renameFolder(tree, id, name)) return itemError(changedItem);
      organize(tree, `Renamed folder to ${name}.`);
    },
  });
}

function vaultFolders() {
  return folders(syncPlaces ? syncedTree(state.tree, new Set(syncPlaces.localIds)) : state.tree);
}

function addFolder(parent, moving = []) {
  const field = nameField(freshName(state.tree));
  const inside = part("select");
  const places = [null, ...vaultFolders().filter(f => f.depth === 1).map(f => f.id)];
  const paths = new Map(places.map(id => [id, pathTo(id)]));
  for (const [id, path] of paths) inside.add(new Option(path, id || "", false, id === parent));
  const preview = part("div", "item-route");
  const source = moving.map(stamp);
  const update = () => {
    itemError("");
    const name = field.value.trim() || "New folder";
    preview.replaceChildren(
      part("span", "", itemIcon("folder"), paths.get(inside.value || null)),
      part("span", "item-accent", itemIcon("folder"), name),
    );
    if (moving.length) preview.append(part("span", "", itemIcon("page"), moveLabel(moving)));
  };
  field.addEventListener("input", update);
  inside.addEventListener("change", update);
  update();
  itemDialog("New folder", moving.length === 1 ? moving[0] : null, [
    part("label", "", "Folder name", field),
    part("label", "", "Inside", inside),
    part("div", "item-group", part("div", "item-detail", part("small", "", moving.length ? "After moving" : "New location"), preview)),
  ], {
    save: moving.length ? "Create and move" : "Create folder",
    back: moving.length ? () => openMoveTo(moving) : null,
    submit() {
      const dest = inside.value || null;
      const name = validName(field, true, dest);
      if (!name) return;
      if (!canNest(state.tree, dest) || paths.get(dest) !== pathTo(dest) ||
          moving.some((id, i) => stamp(id) !== source[i])) return itemError(changedItem);
      if (coveringLock(state.tree, dest)) return itemError("Choose a folder without a password. Folder names aren’t private.");
      const tree = structuredClone(state.tree);
      const id = createFolder(tree, dest);
      if (!id || !renameFolder(tree, id, name)) return itemError(changedItem);
      if (dest) expandFolder(tree, dest);
      if (moving.length) return movePages(moving, id, tree, id);
      organize(tree, `Created ${name} in ${pathTo(dest)}.`, { created: id, reveal: id });
    },
  });
}

function moveLabel(ids) {
  return ids.length === 1 ? pageLabel(ids[0]) : `${ids.length} pages`;
}

function movePages(ids, parent, tree = structuredClone(state.tree), created) {
  if (ids.some(id => !state.order.includes(id) || syncSectionOf(id) === "local")) return itemError(changedItem);
  if (ids.some(id => coveringLock(state.tree, id)?.id !== coveringLock(tree, parent)?.id)) {
    return itemError("This move could change folder password protection. Move between folders without passwords.");
  }
  for (const id of ids) {
    if (folderOf(tree, id) === parent) continue;
    if (!place(tree, id, parent ? { kind: "into", id: parent } : { kind: "root" })) return itemError(changedItem);
    expandTo(tree, id);
  }
  organize(tree, `Moved ${moveLabel(ids)} to ${pathTo(parent, tree)}.`, { created, reveal: ids[0] });
}

function openMoveTo(ids) {
  if (!ids.length || ids.some(id => !state.order.includes(id))) return toast(changedItem);
  const source = ids.map(stamp);
  const current = () => ids.every((id, i) => stamp(id) === source[i]);
  const list = $("[data-item-choices]").content.firstElementChild.cloneNode(true);
  const sections = new Set(ids.map(syncSectionOf));
  if (!sections.has("local")) {
    list.append(command("New folder…", () => current() ? addFolder(null, ids) : itemError(changedItem), "item-accent"));
    for (const dest of [null, ...vaultFolders().map(f => f.id)]) {
      const path = pathTo(dest);
      const here = ids.every(id => folderOf(state.tree, id) === dest);
      const label = itemLabel("folder", dest ? entryOf(state.tree, dest).name : path,
        (dest ? pathTo(folderOf(state.tree, dest)) : "No folder") + (here ? " · Current" : ""));
      const button = command(label, () => {
        if (!current() || pathTo(dest) !== path) return itemError(changedItem);
        movePages(ids, dest);
      });
      button.disabled = here;
      list.append(button);
    }
  }
  if (typeof syncPlaces?.move === "function") {
    for (const dest of syncDestinations()) {
      if (sections.size === 1 && sections.has(dest.id)) continue;
      list.append(command(dest.label, () => {
        if (!current()) return itemError(changedItem);
        closeItem();
        askSyncMove(ids, dest.id === "vault");
      }));
    }
  }
  itemDialog(ids.length === 1 ? "Move to folder" : `Move ${ids.length} pages to`, ids.length === 1 ? ids[0] : null, [list]);
}

function pickPage(id) {
  const field = part("input");
  field.type = "search";
  field.placeholder = "Find a page…";
  field.setAttribute("aria-label", "Find a page to move");
  const list = part("div", "item-group");
  const update = () => {
    list.replaceChildren();
    const query = field.value.trim().toLowerCase();
    for (const pid of state.order) {
      if (folderOf(state.tree, pid) === id || syncSectionOf(pid) === "local") continue;
      const label = itemInfo(pid);
      if (!label.textContent.toLowerCase().includes(query)) continue;
      const original = stamp(pid);
      list.append(command(label, () => {
        if (stamp(id) !== itemStamp || stamp(pid) !== original) return itemError(changedItem);
        movePages([pid], id);
      }));
    }
    if (!list.childElementCount) list.append(part("p", "item-detail", query ? "No matching pages." : "All pages are here."));
  };
  field.addEventListener("input", update);
  update();
  itemDialog("Move a page here", id, [field, list]);
}

function removeFolder(id) {
  const folder = entryOf(state.tree, id);
  const original = layoutKey(folder);
  const list = part("div", "item-group");
  for (const child of folder.children) list.append(itemInfo(child.id));
  const parent = folderOf(state.tree, id);
  const note = folder.children.length ? `Move everything up to ${pathTo(parent)}. No pages go to Recently deleted.`
    : "This folder is empty. No pages will change.";
  const content = [part("p", "", note)];
  if (folder.children.length) content.push(list);
  const blocked = coveringLock(state.tree, id) ? "This folder is password protected. Removing it could change protection."
    : !promoteContents(structuredClone(state.tree), id) ? "A subfolder has the same name as another folder at the destination. Rename it first." : "";
  itemDialog("Remove folder?", id, content, {
    danger: true, save: blocked ? null : "Remove folder",
    submit() {
      const tree = structuredClone(state.tree);
      if (stamp(id) !== itemStamp || layoutKey(entryOf(tree, id)) !== original || !promoteContents(tree, id)) return itemError(changedItem);
      organize(tree, `Removed ${folder.name}. Kept its contents in ${pathTo(parent)}.`, { removed: id });
    },
  });
  if (blocked) itemError(blocked);
}

function itemSettings(id, draft) {
  const node = entryOf(state.tree, id);
  const folder = node.type === "folder";
  const key = (folder ? "order:" : "answers:") + id;
  const saved = store.get(key);
  let value = draft || saved || (folder ? "manual" : "auto");
  const title = folder ? "Page order" : "Answers";
  const choices = folder ? [["manual", "Manual"], ["az", "A–Z"]]
    : [["auto", "App default"], ["column", "Column"], ["inline", "Inline"]];
  const line = !folder && state.active === id && !pageConcealed(id) && resultsExact && resultsText === shownPlain(id)
    ? results.findIndex(answer => answer?.display) : -1;
  const sample = part("div", "item-sample", line < 0 ? "1 + 2" : view.state.doc.line(line + 1).text,
    part("span", "item-accent", line < 0 ? "3" : results[line].display));
  const contents = part("p");
  const preview = next => {
    value = next;
    if (folder) contents.textContent = orderedChildren(node, value).map(entryName).join(" · ") || "No pages yet";
    else sample.classList.toggle("column", value === "column" || (value === "auto" && !settings.hideAnswers));
  };
  preview(value);
  const option = part("div", "item-detail", part("strong", "", title), segments(title, choices, value, preview));
  if (!folder) option.append(sample);
  option.append(part("small", "", folder ? "On this device only. Subfolders keep their own order."
    : `Only this page on this device. The app default is ${settings.hideAnswers ? "Inline" : "Column"}.`));
  const detail = part("div", "item-detail");
  if (folder) detail.append(part("strong", "", "Contents"), contents);
  else if (!pageConcealed(id)) {
    const change = command("Change…", () => {
      closeItem();
      openHandleDialog(id, () => itemSettings(id, value));
    }, "item-accent");
    const handle = state.handles.get(id);
    const count = state.order.filter(pid => pid !== id && !pageConcealed(pid) && shownPlain(pid).includes("@")
      && referencedHandles(shownPlain(pid)).includes(handle.toLowerCase())).length;
    detail.append(part("div", "item-line", part("strong", "", "Reference handle"), change),
      part("code", "", "@" + handle), part("small", "", `Used by ${count} unlocked ${count === 1 ? "page" : "pages"}. Renaming the page keeps this handle.`));
  } else detail.append(part("p", "", "Unlock the page to see its reference handle."));
  const cover = coveringLock(state.tree, id);
  const own = folder ? !!node.lock : ownPageLock(id);
  const scope = own ? (folder ? "Folder password" : "Page password") : cover ? "Protected by a folder password"
    : folder ? "No folder password" : "No page password";
  const note = folder ? "A folder password covers pages without their own." : "A page password protects only this page.";
  const lock = part("div", "item-line", lockIcon(!own && !cover),
    part("div", "", part("strong", "", scope), part("small", "", note)));
  if (!own && !cover) lock.append(command("Lock…", () => {
    closeItem();
    openLock(folder ? "create-folder" : "create-page", id);
  }, "item-accent"));
  itemDialog(folder ? "Folder settings" : "Page settings", id, [part("div", "item-group", option, detail), lock], {
    save: "Save",
    async submit() {
      if (itemBusy) return;
      if (stamp(id) !== itemStamp || store.get(key) !== saved) return itemError(changedItem);
      itemBusy = true;
      el.item.inert = true;
      const ok = await store.set(key, value);
      itemBusy = false;
      el.item.inert = false;
      if (!ok) {
        if (store.get(key) === value) storeAdopt(key, saved);
        return itemError(saveFailed);
      }
      closeItem();
      if (folder) renderSidebar({ keepPlace: true });
      else if (id === state.active) applyAnswerLayout();
    },
  });
}

let switcherIndex = 0;
let switcherOpener;
let switcherHits = [];
const switcherScope = $("[data-switcher-scope]");
const switcherPreview = $("[data-switcher-preview]");

function switcherItems(query) {
  const hits = [];
  if (newFolderCommand(query)) hits.push({ kind: "new-folder", label: "New folder" });
  if (moveFolderCommand(query) && state.active && state.active !== "shared" && pageIds(state.tree).includes(state.active)) {
    hits.push({ kind: "move", label: "Move to folder…" });
  }
  if (renameCommand(query) && state.active && state.active !== "shared") {
    hits.push({ kind: "rename", label: "Rename variable", shortcut: "F2" });
  }
  const q = query.trim().toLowerCase();
  const paths = folderPaths();
  const addPage = (id, text, concealed) => {
    if (syncPlaces && switcherScope.value !== "all" && syncSectionOf(id) !== switcherScope.value) return;
    const label = concealed ? LOCKED_PAGE : heading(text);
    const context = pageContext(id, paths);
    const at = q ? text.toLowerCase().indexOf(q) : -1;
    if (at < 0 && !`${label}\n${context}`.toLowerCase().includes(q)) return;
    let snippet = "";
    if (at >= 0 && !label.toLowerCase().includes(q)) {
      const start = Math.max(text.lastIndexOf("\n", at) + 1, at - 24);
      snippet = (start === at - 24 ? "…" : "") + text.slice(start, at + q.length + 64).split("\n")[0];
    }
    hits.push({ kind: "page", id, label, context, snippet, concealed });
  };
  if (state.shared) addPage("shared", state.shared.text, false);
  for (const id of state.order) addPage(id, pageConcealed(id) ? "" : shownPlain(id), pageConcealed(id));
  return hits;
}

function markMatch(node, text, query) {
  const at = query ? text.toLowerCase().indexOf(query) : -1;
  if (at < 0) {
    node.textContent = text;
    return;
  }
  const match = document.createElement("mark");
  match.textContent = text.slice(at, at + query.length);
  node.append(text.slice(0, at), match, text.slice(at + query.length));
}

function highlightSwitcher() {
  const hit = switcherHits[switcherIndex];
  switcherPreview.hidden = !hit?.id || hit.concealed;
  if (!hit) {
    el.switcherQuery.removeAttribute("aria-activedescendant");
    return;
  }
  const current = el.switcherHits.children[switcherIndex];
  $("[aria-selected]", el.switcherHits)?.removeAttribute("aria-selected");
  current.setAttribute("aria-selected", "true");
  el.switcherQuery.setAttribute("aria-activedescendant", current.id);
  current.scrollIntoView({ block: "nearest" });
}

function renderSwitcher() {
  if (!el.switcherHits) return;
  const query = el.switcherQuery.value.trim().toLowerCase();
  const hits = switcherItems(query);
  const selected = switcherHits[switcherIndex]?.id;
  if (selected) switcherIndex = Math.max(0, hits.findIndex(hit => hit.id === selected));
  switcherHits = hits;
  if (switcherIndex >= hits.length) switcherIndex = Math.max(0, hits.length - 1);
  el.switcherHits.replaceChildren();
  $("[data-switcher-count]").textContent = hits.length
    ? `${hits.length} ${hits.length === 1 ? "result" : "results"} · ↑ ↓ to choose`
    : "No results";
  if (!hits.length) {
    const empty = document.createElement("p");
    empty.className = "confirm-note";
    empty.textContent = "No matching pages. Try another title, folder, handle or line.";
    el.switcherHits.append(empty);
  }
  hits.forEach((hit, i) => {
    const button = document.createElement("button");
    button.type = "button";
    button.id = `page-hit-${i}`;
    button.tabIndex = -1;
    button.setAttribute("role", "option");
    const label = document.createElement("span");
    markMatch(label, hit.label, query);
    button.append(label);
    for (const value of [hit.context, hit.snippet]) {
      if (!value) continue;
      const detail = document.createElement("small");
      markMatch(detail, value, query);
      button.append(detail);
    }
    if (hit.shortcut) {
      const keys = document.createElement("kbd");
      keys.textContent = hit.shortcut;
      button.append(keys);
    }
    button.addEventListener("click", () => followSwitcher(hit));
    el.switcherHits.append(button);
  });
  highlightSwitcher();
}

function openSwitcher(resume = false) {
  if (EMBED || !el.switcher) return;
  if (!resume) {
    switcherOpener = el.menu.contains(document.activeElement) ? el.menuButton : document.activeElement;
    switcherIndex = 0;
    switcherHits = [];
    el.switcherQuery.value = "";
    switcherScope.hidden = !syncPlaces;
    switcherScope.replaceChildren(new Option("All pages", "all"), new Option(syncPlaces?.vaultName || "My pages", "vault"), new Option("On this device", "local"));
  }
  closeSideMenus();
  closeMenu();
  closeRowMenu();
  el.switcher.hidden = false;
  renderSwitcher();
  el.switcherQuery.focus();
}

function closeSwitcher(restore = true) {
  if (el.switcher.hidden) return;
  el.switcher.hidden = true;
  el.switcherHits.replaceChildren();
  if (restore) {
    switcherHits = [];
    if (switcherOpener === view.contentDOM) view.focus();
    else if (switcherOpener?.isConnected && switcherOpener !== document.body) switcherOpener.focus({ preventScroll: true });
    else el.menuButton.focus();
  }
}

function followSwitcher(hit, inspect = false) {
  if (!hit) return;
  if (inspect && hit.id && !hit.concealed) {
    closeSwitcher(false);
    openPagePreview(hit.id, null, true);
    return;
  }
  closeSwitcher(false);
  switcherHits = [];
  if (hit.kind === "new-folder") addFolder(null);
  else if (hit.kind === "move") openMoveTo([state.active]);
  else if (hit.kind === "rename") renameAtCaret();
  else if (hit.id) select(hit.id);
}

function mountRowMenu() {
  const menu = el.rowMenu;
  if (!menu) return;
  if (menu.parentElement !== document.body) document.body.append(menu);
  if (typeof menu.showPopover === "function") menu.setAttribute("popover", "manual");
}

function closeRowMenu(restore = false) {
  const menu = el.rowMenu;
  if (!menu || menu.hidden) return;
  const id = itemTarget;
  if (typeof menu.hidePopover === "function" && menu.matches(":popover-open")) menu.hidePopover();
  menu.hidden = true;
  menu.replaceChildren();
  markTarget(null);
  if (restore && id) $(`.side-row[data-id="${CSS.escape(id)}"] .row-more`, el.sheets)?.focus({ preventScroll: true });
}

el.rowMenu.addEventListener("keydown", event => {
  const buttons = $$("button", el.rowMenu);
  const at = buttons.indexOf(event.target);
  if (!["ArrowDown", "ArrowUp", "Home", "End", "Tab", "Escape"].includes(event.key)) return;
  event.preventDefault();
  event.stopPropagation();
  if (event.key === "Escape") return closeRowMenu(true);
  const delta = event.key === "ArrowUp" || event.shiftKey ? -1 : 1;
  const index = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 : (at + delta + buttons.length) % buttons.length;
  buttons[index]?.focus();
});

function openMenu(x, y, items, anchor, id = null) {
  const menu = el.rowMenu;
  if (!menu) return;
  mountRowMenu();
  markTarget(id);
  menu.toggleAttribute("data-target", !!id);
  menu.replaceChildren();
  if (id) menu.append(itemInfo(id), document.createElement("hr"));
  for (const item of items) {
    if (item === "sep") {
      menu.append(document.createElement("hr"));
      continue;
    }
    const button = document.createElement("button");
    button.type = "button";
    button.setAttribute("role", "menuitem");
    if (item.icon) button.append(itemIcon(item.icon));
    button.append(item.label);
    if (item.danger) button.className = "danger";
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      const changed = id && stamp(id) !== itemStamp;
      closeRowMenu(true);
      if (changed) return toast(changedItem);
      item.run();
    });
    menu.append(button);
  }
  menu.hidden = false;
  menu.style.visibility = "hidden";
  menu.style.margin = "0";
  menu.style.right = "auto";
  menu.style.bottom = "auto";
  menu.style.left = "0px";
  menu.style.top = "0px";
  if (typeof menu.showPopover === "function" && !menu.matches(":popover-open")) menu.showPopover();
  const size = menu.getBoundingClientRect();
  const placed = placeRowMenu(x, y, size, { width: window.innerWidth, height: window.innerHeight }, anchor);
  menu.style.left = `${placed.left}px`;
  menu.style.top = `${placed.top}px`;
  menu.style.visibility = "";
  $("button", menu)?.focus({ preventScroll: true });
}

el.rowMenu.addEventListener("click", event => {
  if (event.target === el.rowMenu) closeRowMenu(true);
});

function openBlankMenu(x, y) {
  openMenu(x, y, [
    { label: "New page", run: () => action("new") },
    { label: "New folder", run: () => addFolder(null) },
  ]);
}

function nudge(id, step) {
  if (store.get("order:" + folderOf(state.tree, id)) === "az") return toast("Choose Manual in Folder settings to reorder pages.");
  if (!moveSibling(state.tree, id, step)) return;
  syncOrder();
  saveIndex();
  renderSidebar();
}

function openRowMenu(row, x, y, anchor) {
  if (!row) return;
  flushSave();
  const id = row.dataset.id;
  if (row.dataset.kind === "folder") {
    const items = [
      { label: "New page here…", icon: "page", run: () => newPageHere(id) },
      { label: "Move a page here…", icon: "move", run: () => pickPage(id) },
    ];
    if (canNest(state.tree, id)) items.push({ label: "New subfolder…", icon: "folder", run: () => addFolder(id) });
    items.push("sep", { label: "Rename folder…", icon: "rename", run: () => openFolderRename(id) });
    items.push({ label: "Folder settings…", icon: "settings", run: () => itemSettings(id) });
    items.push("sep");
    const flock = folderLockState(id);
    if (flock === "none") items.push({ label: "Lock…", run: () => openLock("create-folder", id) });
    else if (flock === "closed") items.push({ label: "Unlock…", run: () => openLock("unlock-folder", id) });
    else if (flock === "open") {
      items.push({ label: "Change password…", run: () => openLock("change-folder", id) });
      items.push({ label: "Remove lock…", run: () => openLock("remove-folder", id) });
    }
    if (anyUnlocked()) items.push({ label: "Lock now", run: () => lockNow() });
    items.push("sep", { label: "Remove folder…", run: () => removeFolder(id) });
    items.push({ label: "Delete folder and pages…", danger: true, run: () => deleteFolder(id) });
    openMenu(x, y, items, anchor, id);
    return;
  }
  const ends = siblingEnds(state.tree, id);
  const items = [];
  if (!pageConcealed(id)) items.push({ label: "Rename page…", icon: "rename", run: () => renamePage(id) });
  items.push({
    label: "Move to…",
    icon: "move",
    run: () => openMoveTo(sidePick.has(id) ? [...sidePick] : [id]),
  });
  if (!pageConcealed(id)) items.push({ label: "Preview & share…", run: () => openPagePreview(id, row) });
  items.push("sep", { label: "Page settings…", icon: "settings", run: () => itemSettings(id) });
  if (store.get("order:" + folderOf(state.tree, id)) !== "az") {
    if (!ends.first) items.push({ label: "Move up", run: () => nudge(id, -1) });
    if (!ends.last) items.push({ label: "Move down", run: () => nudge(id, 1) });
  }
  if (syncPlaces && typeof syncPlaces.move === "function") {
    items.push({
      label: sidePick.has(id) ? "Deselect" : "Select",
      run: () => {
        if (sidePick.has(id)) sidePick.delete(id);
        else sidePick.add(id);
        sideAnchor = id;
        renderSidebar();
      },
    });
  }
  items.push("sep");
  const covered = !!(coveringLock(state.tree, id) && !individualLock(id));
  const choice = pageLockChoice(id);
  if (choice === "unlock") items.push({ label: "Unlock…", run: () => openLock("unlock-page", id) });
  else if (choice === "create") items.push({ label: "Lock…", run: () => openLock("create-page", id) });
  else if (choice === "relock" && !covered) {
    items.push({ label: "Lock now", run: () => lockNow() });
    items.push({ label: "Change password…", run: () => openLock("change-page", id) });
  } else if (choice === "relock") items.push({ label: "Lock now", run: () => lockNow() });
  if (ownPageLock(id)) items.push({ label: "Remove lock…", run: () => openLock("remove-page", id) });
  items.push("sep", { label: "Delete page", danger: true, run: () => deletePage(id) });
  openMenu(x, y, items, anchor, id);
}

let drag = null;
let ignoreClick = false;
let expandHover = null;

function ensureChip() {
  let chip = document.querySelector(".drag-chip");
  if (!chip) {
    chip = document.createElement("div");
    chip.className = "drag-chip";
    chip.hidden = true;
    document.body.append(chip);
  }
  return chip;
}

function showChip() {
  const chip = ensureChip();
  const count = drag.kind === "page" && sidePick.has(drag.id) ? sidePick.size : 1;
  chip.textContent = count > 1
    ? `${count} pages`
    : drag.kind === "folder"
      ? folders(state.tree).find((folder) => folder.id === drag.id)?.name || "Folder"
      : pageLabel(drag.id);
  chip.hidden = false;
}

function moveChip(x, y) {
  const chip = ensureChip();
  const width = chip.offsetWidth || 120;
  chip.style.left = `${Math.max(8, Math.min(x + 12, window.innerWidth - width - 8))}px`;
  chip.style.top = `${Math.max(8, Math.min(y + 14, window.innerHeight - 36))}px`;
}

function hideChip() {
  const chip = document.querySelector(".drag-chip");
  if (chip) chip.hidden = true;
}

function paintDrop() {
  if (!el.sheets) return;
  el.sheets.classList.remove("drop-end");
  for (const row of el.sheets.querySelectorAll(".side-row")) {
    row.classList.remove("drop-before", "drop-after", "drop-into");
  }
  for (const label of el.sheets.querySelectorAll(".side-sync-label")) label.classList.remove("drop-into");
  if (!drag?.active || !drag.spot) return;
  if (drag.spot.kind === "sync") {
    el.sheets.querySelector(`[data-drop-section="${drag.spot.section}"]`)?.classList.add("drop-into");
    return;
  }
  if (drag.spot.kind === "root") {
    el.sheets.classList.add("drop-end");
    return;
  }
  const row = [...el.sheets.querySelectorAll(".side-row")].find((item) => item.dataset.id === drag.spot.id);
  if (!row) return;
  row.classList.add(drag.spot.kind === "before" ? "drop-before" : drag.spot.kind === "after" ? "drop-after" : "drop-into");
}

function chooseSpot(row, clientY) {
  const id = row.dataset.id;
  if (id === drag.id) return null;
  const rect = row.getBoundingClientRect();
  const ratio = rect.height ? (clientY - rect.top) / rect.height : 0.5;
  let spot = row.dataset.kind === "folder" && ratio > 0.28 && ratio < 0.72
    ? { kind: "into", id }
    : { kind: ratio < 0.5 ? "before" : "after", id };
  if (spot.kind === "into" && !validDrop(state.tree, drag.id, spot)) {
    spot = { kind: ratio < 0.5 ? "before" : "after", id };
  }
  return validDrop(state.tree, drag.id, spot) ? spot : null;
}

function spotAt(x, y) {
  const hit = document.elementFromPoint(x, y);
  const row = hit?.closest?.(".side-row");
  if (syncPlaces && drag?.kind === "page") {
    const sectionNode = hit?.closest?.("[data-drop-section]");
    let target = sectionNode && el.sheets.contains(sectionNode) ? sectionNode.dataset.dropSection : null;
    if (!target && row && el.sheets.contains(row) && row.dataset.kind === "page") {
      target = row.dataset.place === "local" ? "local" : row.dataset.place === "synced" ? "vault" : null;
    }
    const fill = hit?.closest?.(".side-fill");
    if (!target && fill && el.sheets.contains(fill)) target = "local";
    const from = syncSectionOf(drag.id);
    if (target && from && target !== from) return { kind: "sync", section: target };
  }
  if (row && el.sheets.contains(row) && row.dataset.kind !== "shared") return chooseSpot(row, y);
  if (hit?.closest?.("[data-sheets]") && validDrop(state.tree, drag.id, { kind: "root" })) return { kind: "root" };
  return null;
}

function noteExpand(x, y) {
  const row = document.elementFromPoint(x, y)?.closest?.(".side-row");
  if (!row || row.dataset.kind !== "folder" || row.dataset.collapsed !== "1" || row.dataset.id === drag.id) {
    expandHover = null;
    return;
  }
  const id = row.dataset.id;
  const now = performance.now();
  if (expandHover?.id !== id) expandHover = { id, at: now };
  else if (now - expandHover.at >= 450 && expandFolder(state.tree, id)) {
    saveIndex();
    expandHover = { id, at: Infinity };
    renderSidebar();
  }
}

function trackDrag(on) {
  const mode = on ? "addEventListener" : "removeEventListener";
  window[mode]("pointermove", onSidePointerMove, { passive: false });
  window[mode]("pointerup", onSidePointerUp);
  window[mode]("pointercancel", onSidePointerUp);
}

function onSidePointerDown(e) {
  if (e.button !== 0 || drag) return;
  const row = e.target.closest?.(".side-row");
  if (!row || (row.dataset.kind !== "page" && row.dataset.kind !== "folder")) return;
  if (e.target.closest(".row-more, .chevron")) return;
  drag = { id: row.dataset.id, kind: row.dataset.kind, pointerId: e.pointerId, x: e.clientX, y: e.clientY, active: false, spot: null };
  trackDrag(true);
}

function onSidePointerMove(e) {
  if (!drag || e.pointerId !== drag.pointerId) return;
  const dx = e.clientX - drag.x;
  const dy = e.clientY - drag.y;
  if (!drag.active) {
    if (Math.hypot(dx, dy) < 8) return;
    if (e.pointerType === "touch" && Math.abs(dy) > Math.abs(dx)) {
      trackDrag(false);
      drag = null;
      return;
    }
    drag.active = true;
    el.sheets.setPointerCapture?.(e.pointerId);
    document.body.classList.add("dragging-side");
    showChip();
  }
  e.preventDefault();
  moveChip(e.clientX, e.clientY);
  const spot = spotAt(e.clientX, e.clientY);
  if (JSON.stringify(spot) !== JSON.stringify(drag.spot)) {
    drag.spot = spot;
    paintDrop();
  }
  noteExpand(e.clientX, e.clientY);
}

function onSidePointerUp(e) {
  if (!drag || e.pointerId !== drag.pointerId) return;
  const finished = drag;
  drag = null;
  expandHover = null;
  trackDrag(false);
  hideChip();
  document.body.classList.remove("dragging-side");
  if (e.type === "pointercancel" || !finished.active) return;
  // The click that finishes the drag must not also open the page. A later
  // click, after the confirm dialog, still opens the page it lands on.
  ignoreClick = true;
  setTimeout(() => {
    ignoreClick = false;
  }, 0);
  if (finished.spot?.kind === "sync") {
    const ids = finished.kind === "page" && sidePick.has(finished.id) ? [...sidePick] : [finished.id];
    askSyncMove(ids, finished.spot.section === "vault");
  } else if (finished.spot) applyPlace(finished.id, finished.spot);
  renderSidebar();
}

function onSideClick(e) {
  if (ignoreClick) {
    ignoreClick = false;
    return;
  }
  const more = e.target.closest?.(".row-more");
  if (more) {
    e.stopPropagation();
    e.preventDefault();
    const row = more.closest(".side-row");
    const rect = more.getBoundingClientRect();
    openRowMenu(row, rect.left, rect.bottom + 4, rect);
    return;
  }
  const row = e.target.closest?.(".side-row");
  if (!row) return;
  if (row.dataset.kind === "page" && syncPlaces && (e.ctrlKey || e.metaKey)) {
    if (sidePick.has(row.dataset.id)) sidePick.delete(row.dataset.id);
    else sidePick.add(row.dataset.id);
    sideAnchor = row.dataset.id;
    renderSidebar();
    return;
  }
  if (row.dataset.kind === "page" && syncPlaces && e.shiftKey && sideAnchor) {
    const order = [...el.sheets.querySelectorAll(".side-row[data-kind='page']")].map((item) => item.dataset.id);
    const from = order.indexOf(sideAnchor);
    const to = order.indexOf(row.dataset.id);
    if (from >= 0 && to >= 0) {
      const [lo, hi] = from < to ? [from, to] : [to, from];
      sidePick = new Set(order.slice(lo, hi + 1));
      renderSidebar();
      return;
    }
  }
  if (row.dataset.kind === "page" && sidePick.size && !e.shiftKey && !e.ctrlKey && !e.metaKey) sidePick.clear();
  if (row.dataset.kind === "page") sideAnchor = row.dataset.id;
  if (row.dataset.kind === "folder") {
    toggleFolder(state.tree, row.dataset.id);
    saveIndex();
    renderSidebar();
    return;
  }
  if (el.page.classList.contains("drawer")) el.page.classList.add("instant-side-close");
  select(row.dataset.id);
}

function onSideContext(e) {
  if (!e.target.closest?.(".side-row, .side-fill, .sheet-list")) return;
  e.preventDefault();
  const row = e.target.closest?.(".side-row");
  if (!row || row.dataset.kind === "shared") openBlankMenu(e.clientX, e.clientY);
  else openRowMenu(row, e.clientX, e.clientY);
}

if (el.sheets) {
  el.sheets.addEventListener("pointerdown", onSidePointerDown);
  el.sheets.addEventListener("pointermove", onSidePointerMove, { passive: false });
  el.sheets.addEventListener("pointerup", onSidePointerUp);
  el.sheets.addEventListener("pointercancel", onSidePointerUp);
  el.sheets.addEventListener("click", onSideClick);
  el.sheets.addEventListener("contextmenu", onSideContext);
}

function filterSwitcher() {
  switcherHits = [];
  switcherIndex = 0;
  renderSwitcher();
}
el.switcherQuery?.addEventListener("input", filterSwitcher);
switcherScope.addEventListener("change", filterSwitcher);
switcherPreview.addEventListener("click", () => followSwitcher(switcherHits[switcherIndex], true));
el.switcherQuery?.addEventListener("keydown", (e) => {
  if (e.isComposing) return;
  const hits = switcherHits;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    if (!hits.length) return;
    switcherIndex = (switcherIndex + (e.key === "ArrowDown" ? 1 : hits.length - 1)) % hits.length;
    highlightSwitcher();
  } else if (e.key === "Enter") {
    e.preventDefault();
    followSwitcher(hits[switcherIndex], e.shiftKey);
  } else if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    closeSwitcher();
  }
});

// A tap beside the open phone drawer closes it when the finger lifts.
// The press is swallowed, so the editor underneath does not take a caret,
// a selection, or the keyboard.
let drawerTap = null;
let drawerSwallowUntil = 0;

function caretSnapshot() {
  const main = view.state.selection.main;
  return { anchor: main.anchor, head: main.head, focused: view.hasFocus };
}

function restoreCaret(snap) {
  if (!snap) return;
  const main = view.state.selection.main;
  if (main.anchor !== snap.anchor || main.head !== snap.head) {
    const max = view.state.doc.length;
    view.dispatch({
      selection: { anchor: Math.min(snap.anchor, max), head: Math.min(snap.head, max) },
    });
  }
  if (snap.focused) return;
  const blurEditor = () => {
    const active = document.activeElement;
    if (view.hasFocus || active === view.contentDOM || (active && view.dom.contains(active))) view.contentDOM.blur();
  };
  blurEditor();
  window.setTimeout(blurEditor, 0);
  window.setTimeout(blurEditor, 320);
}

function takeDrawerTap(event) {
  if (pageDecision()) return;
  if (drawerTap) {
    event.preventDefault();
    event.stopPropagation();
    return;
  }
  const node = event.target instanceof Element ? event.target : event.target?.parentElement;
  if (!swallowDrawerTap(node, {
    drawer: el.page.classList.contains("drawer"),
    narrow: matchMedia("(max-width: 760px)").matches,
  })) return;
  drawerTap = caretSnapshot();
  event.preventDefault();
  event.stopPropagation();
}

function finishDrawerTap(event) {
  if (!drawerTap) return;
  event.preventDefault();
  event.stopPropagation();
  const snap = drawerTap;
  drawerTap = null;
  drawerSwallowUntil = performance.now() + 400;
  closeRowMenu();
  if (el.page.classList.contains("drawer")) setDrawer(false);
  restoreCaret(snap);
  el.page.classList.add("drawer-swallow");
  window.setTimeout(() => el.page.classList.remove("drawer-swallow"), 450);
}

// On a phone, a swipe in from the left edge opens the pages, and a swipe to
// the left closes them. The drawer follows the finger. A page row is left
// alone: a sideways drag on it moves that page.
const SWIPE_EDGE = 32;
const SWIPE_HOLD = 250;
let swipe = null;

function swipeStart(event) {
  if (pageDecision()) return;
  swipe = null;
  if (event.touches.length !== 1 || drag || !matchMedia("(max-width: 760px)").matches) return;
  const node = event.target instanceof Element ? event.target : event.target?.parentElement;
  const open = el.page.classList.contains("drawer");
  const touch = event.touches[0];
  if (open) {
    if (node?.closest(".side-row, .bar, [data-row-menu], .confirm, .settings, .item-sheet, .toast")) return;
  } else {
    const side = document.getElementById("side");
    const inset = side ? parseFloat(getComputedStyle(side).paddingLeft) || 0 : 0;
    if (touch.clientX > SWIPE_EDGE + inset) return;
    if (nestedDialogOpen() || (el.settings && !el.settings.hidden) || node?.closest(".bar")) return;
  }
  swipe = { open, x: touch.clientX, y: touch.clientY, at: event.timeStamp, active: false, dx: 0, width: 0 };
}

function swipeMove(event) {
  if (!swipe || !event.touches[0]) return;
  const side = document.getElementById("side");
  const touch = event.touches[0];
  const dx = touch.clientX - swipe.x;
  const dy = touch.clientY - swipe.y;
  if (!swipe.active) {
    // A finger that rests first is placing the caret or picking words.
    if (event.timeStamp - swipe.at > SWIPE_HOLD) {
      swipe = null;
      return;
    }
    if (Math.hypot(dx, dy) < 10) return;
    if (!side || Math.abs(dy) > Math.abs(dx) || (swipe.open ? dx > 0 : dx < 0)) {
      swipe = null;
      return;
    }
    swipe.active = true;
    swipe.width = side.getBoundingClientRect().width;
    side.style.transition = "none";
    if (!swipe.open) setDrawer(true);
  }
  if (event.cancelable) event.preventDefault();
  swipe.dx = dx;
  const shift = swipe.open ? Math.max(-swipe.width, Math.min(0, dx)) : Math.min(0, dx - swipe.width);
  side.style.transform = `translate3d(${shift}px, 0, 0)`;
  // The dimming follows the drawer.
  el.page.style.setProperty("--drawer-shown", String(Math.max(0, Math.min(1, 1 + shift / swipe.width))));
}

function swipeEnd(event) {
  if (!swipe) return;
  const done = swipe;
  swipe = null;
  if (!done.active) return;
  const side = document.getElementById("side");
  if (side) {
    side.style.transition = "";
    side.style.transform = "";
  }
  el.page.style.removeProperty("--drawer-shown");
  const speed = Math.abs(done.dx) / Math.max(1, event.timeStamp - done.at);
  const far = event.type !== "touchcancel" && (Math.abs(done.dx) > done.width / 3 || speed > 0.5);
  setDrawer(done.open ? !far : far);
  // The lift that ends a swipe is not a tap on the page.
  drawerSwallowUntil = performance.now() + 400;
}

document.addEventListener("touchstart", takeDrawerTap, { capture: true, passive: false });
document.addEventListener("pointerdown", takeDrawerTap, { capture: true, passive: false });
document.addEventListener("mousedown", takeDrawerTap, { capture: true, passive: false });
document.addEventListener("touchend", finishDrawerTap, { capture: true, passive: false });
document.addEventListener("pointerup", finishDrawerTap, { capture: true, passive: false });
document.addEventListener("pointercancel", finishDrawerTap, { capture: true, passive: false });
// After the tap handlers, so a swipe that ends has the last word on the drawer.
document.addEventListener("touchstart", swipeStart, { capture: true, passive: true });
document.addEventListener("touchmove", swipeMove, { capture: true, passive: false });
document.addEventListener("touchend", swipeEnd, { capture: true });
document.addEventListener("touchcancel", swipeEnd, { capture: true });

document.addEventListener("click", (event) => {
  if (!drawerTap && performance.now() >= drawerSwallowUntil) return;
  const node = event.target instanceof Element ? event.target : event.target?.parentElement;
  if (node?.closest(".side, .sheets-toggle, .bar, [data-row-menu], .settings, .confirm, .confirm-scrim, .removal-ask, .item-sheet, .toast")) return;
  event.preventDefault();
  event.stopPropagation();
  if (el.page.classList.contains("drawer")) setDrawer(false);
}, true);

document.addEventListener("click", (e) => {
  if (!pagesReady && e.target.closest?.("button:disabled")) return;
  if (!e.target.closest?.("[data-row-menu]")) closeRowMenu();
  const button = e.target.closest?.("[data-action]");
  const tab = e.target.closest?.("[data-settings-tab]");
  if (tab) showSettingsTab(tab.dataset.settingsTab);
  if (button?.dataset.action === "settings") button.focus({ preventScroll: true });
  if (button) action(button.dataset.action);
  const submenu = e.target.closest?.("[data-menu-open]");
  if (submenu && el.menu?.contains(submenu)) {
    showMenuPanel(submenu.dataset.menuOpen);
    queueMicrotask(() => focusMenuItem(0));
  }
  const back = e.target.closest?.("[data-menu-back]");
  if (back && el.menu?.contains(back)) {
    showMenuPanel("page");
    queueMicrotask(() => focusMenuItem(0));
  }
  if (e.target.closest?.("[data-menu-button]")) {
    const willOpen = el.menu.hidden;
    el.menu.hidden = !willOpen;
    el.menuButton.setAttribute("aria-expanded", String(willOpen));
    if (willOpen) {
      showMenuPanel("page");
      syncLockMenu();
      queueMicrotask(() => focusMenuItem(0));
    }
  } else if (!e.target.closest?.("[data-menu]")) closeMenu();
  if (e.target.closest?.("[data-scrim]")) setDrawer(false);
});

function showMenuPanel(name) {
  if (!el.menu) return;
  for (const panel of el.menu.querySelectorAll("[data-menu-panel]")) {
    panel.hidden = panel.dataset.menuPanel !== name;
  }
}

function activeMenuItems() {
  const panel = el.menu?.querySelector("[data-menu-panel]:not([hidden])");
  if (!panel) return [];
  return [...panel.querySelectorAll('[role="menuitem"]')].filter((node) => !node.hidden);
}

function focusMenuItem(index) {
  const items = activeMenuItems();
  if (!items.length) return;
  items[(index + items.length) % items.length].focus();
}

function syncLockMenu() {
  const choice = pageLockChoice(state.active);
  const lockBtn = el.menu?.querySelector('[data-action="lock"]');
  const removeBtn = el.menu?.querySelector('[data-action="remove-lock"]');
  const labels = { create: "Lock…", relock: "Lock now", unlock: "Unlock…", none: "Lock…" };
  if (lockBtn) {
    lockBtn.textContent = labels[choice] || "Lock…";
    lockBtn.hidden = choice === "none";
  }
  if (removeBtn) removeBtn.hidden = !ownPageLock(state.active);
}

function closeMenu() {
  if (!el.menu) return;
  el.menu.hidden = true;
  el.menuButton.setAttribute("aria-expanded", "false");
  showMenuPanel("page");
}

function inNameField(target) {
  const node = target instanceof Element ? target : target?.parentElement;
  return !!node?.closest("input[data-rename-input], .rename-pop input, input[data-handle-input]");
}

function pageDecision() {
  if (!el.confirm.hidden) return el.confirm;
  if (!el.pick.hidden) return el.pick;
  if (!el.switcher.hidden) return el.switcher;
  if (!el.settings.hidden) return null;
  if (!el.pagePreview.hidden) return el.pagePreview;
  if (preview) return el.preview;
  return null;
}

function decisionItems(panel) {
  const items = settingsFocusable(panel);
  if (panel === el.preview) items.push(el.previewBody);
  return items;
}

function cancelQuestion() {
  const mode = el.confirm.dataset.mode;
  sourceReview = null;
  el.confirm.hidden = true;
  if (mode === "purge" && preview) $('[data-action="purge-trash"]').focus();
  else if (mode === "empty") $(".deleted-empty")?.focus();
  else if (mode === "connect") $("[data-sources]").focus();
  else if (el.page.classList.contains("drawer")) sideSearch.focus({ preventScroll: true });
  else if (el.settings.hidden) el.menuButton.focus();
}

addEventListener("focusin", event => {
  const panel = pageDecision();
  if (!panel || panel.contains(event.target) || (panel === el.preview && event.target === el.previewBody)) return;
  const safe = $("[data-confirm-no], [data-pick-later], [data-switcher-query]", panel);
  (safe || decisionItems(panel)[0])?.focus({ preventScroll: true });
}, true);

addEventListener("click", event => {
  const panel = pageDecision();
  if (!panel || panel.contains(event.target) || (panel === el.preview && event.target === el.previewBody)) return;
  event.preventDefault();
  event.stopImmediatePropagation();
}, true);

addEventListener(
  "keydown",
  (e) => {
    if (el.item.open || !el.rowMenu.hidden) return;
    const panel = pageDecision();
    const mod = e.ctrlKey || e.metaKey;
    if (panel) {
      if (e.key === "Escape" || (mod && !e.shiftKey && (panel === el.switcher && e.key.toLowerCase() === "j"
          || panel === el.pagePreview && e.key.toLowerCase() === "p"))) {
        e.preventDefault();
        e.stopPropagation();
        if (e.repeat || e.isComposing) return;
        if (panel === el.confirm) cancelQuestion();
        else if (panel === el.pick) deferPick();
        else if (panel === el.switcher) closeSwitcher();
        else if (panel === el.pagePreview) closePagePreview(true);
        else backToTrash(preview.id);
      } else if (e.key === "Tab") {
        const items = decisionItems(panel);
        const index = items.indexOf(document.activeElement);
        if (index < 0 || (e.shiftKey ? index === 0 : index === items.length - 1)) {
          e.preventDefault();
          (e.shiftKey ? items.at(-1) : items[0])?.focus();
        }
      } else if ((mod && ["f", "p", "j", "s", "m", "l", "b", ",", "\\"].includes(e.key.toLowerCase()))
          || (e.target instanceof Node && !panel.contains(e.target) && e.target !== el.previewBody)) {
        e.preventDefault();
        e.stopPropagation();
      }
      return;
    }
    if (!el.settings.hidden) {
      if (mod && !e.shiftKey && !e.altKey) {
        if (e.key === "\\" && pagesReady && !nestedDialogOpen()) toggleAnswers();
        if ([",", "\\", "j", "p", "b", "f"].includes(e.key.toLowerCase())) e.preventDefault();
      }
      return;
    }
    if (mod && nestedDialogOpen()) return;
    if (e.key === "Escape" && !pageFindBar.hidden && (pageFindBar.contains(e.target) || view.hasFocus)) {
      e.preventDefault(); e.stopPropagation(); closePageFind(); return;
    }
    // A folder name, a variable rename, or a handle is a normal text field.
    if (inNameField(e.target)) return;
    if (el.menu && !el.menu.hidden) {
      const items = activeMenuItems();
      const index = items.indexOf(document.activeElement);
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        const delta = e.key === "ArrowDown" ? 1 : -1;
        focusMenuItem(index < 0 ? 0 : index + delta);
        return;
      }
      if (e.key === "ArrowRight" && document.activeElement?.dataset?.menuOpen) {
        e.preventDefault();
        e.stopPropagation();
        showMenuPanel(document.activeElement.dataset.menuOpen);
        focusMenuItem(0);
        return;
      }
      if (e.key === "ArrowLeft" && el.menu.querySelector('[data-menu-panel="copy"]:not([hidden])')) {
        e.preventDefault();
        e.stopPropagation();
        showMenuPanel("page");
        focusMenuItem(0);
        return;
      }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "f") {
      e.preventDefault();
      e.stopPropagation();
      openPageFind();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "b") {
      e.preventDefault();
      if (overlayWidth.matches) {
        setDrawer(!el.page.classList.contains("drawer"));
      } else if (el.workspace) {
        setSide(el.workspace.classList.contains("collapsed"));
      }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "j") {
      e.preventDefault();
      e.stopPropagation();
      if (!pagesReady) return;
      if (el.switcher && !el.switcher.hidden) closeSwitcher();
      else openSwitcher();
    }
    if (pagesReady && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      const tag = document.activeElement?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      if (nestedDialogOpen()) return;
      if (state.active && state.active !== "shared") {
        e.preventDefault();
        e.stopPropagation();
        nudge(state.active, e.key === "ArrowUp" ? -1 : 1);
      }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && e.shiftKey && e.key.toLowerCase() === "l") {
      e.preventDefault();
      if (pagesReady && !refuseConcealed()) {
        openPagePreview();
        $('[name="output"][value="link"]').click();
      }
    }
    // Ctrl+, opens settings. Ctrl+\ hides the answers column. Ctrl+P previews
    // the page (and must not open the browser's print dialog).
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (e.key === "," || e.key === "\\" || e.key.toLowerCase() === "p")) {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === ",") openSettings();
      else if (!pagesReady) return;
      else if (e.key === "\\") toggleAnswers();
      else if (!e.repeat) togglePagePreview();
    }
  },
  true,
);
addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (el.switcher && !el.switcher.hidden) {
      closeSwitcher();
      return;
    }
    if (el.lock && !el.lock.hidden) {
      closeLock();
      return;
    }
    if (el.syncMove && !el.syncMove.hidden) {
      closeSyncMove();
      return;
    }
    if (el.rowMenu && !el.rowMenu.hidden) {
      closeRowMenu();
      return;
    }
    if (el.handleDialog && !el.handleDialog.hidden) {
      closeHandleDialog();
      return;
    }
    if (el.settings && !el.settings.hidden) {
      if (!$("[data-reset-confirmation]").hidden) action("cancel-reset");
      else if (backFromSync()) return;
      else if (!settingsBack.hidden) showSettingsTab();
      else closeSettings();
      return;
    }
    if (el.menu && !el.menu.hidden && el.menu.querySelector('[data-menu-panel="copy"]:not([hidden])')) {
      showMenuPanel("page");
      focusMenuItem(0);
      return;
    }
    closeMenu();
    setDrawer(false);
  }
});
let handleTarget = null;
function openHandleDialog(id = state.active, back = null) {
  if (!el.handleDialog || !state.order.includes(id)) return;
  if (pageConcealed(id)) return toast("Unlock this page first.");
  handleTarget = { id, back, stamp: stamp(id) };
  const handle = state.handles.get(id);
  el.handleTitle.textContent = `Handle for “${pageLabel(id)}” · @${handle}`;
  el.handleInput.value = handle;
  el.handleNote.textContent = "";
  el.handleNote.classList.remove("handle-error");
  el.handleDialog.hidden = false;
  el.handleInput.focus();
  el.handleInput.select();
}

function closeHandleDialog(restore = true) {
  el.handleDialog.hidden = true;
  const target = handleTarget;
  handleTarget = null;
  el.handleInput.value = el.handleNote.textContent = el.handleTitle.textContent = "";
  if (!restore) return;
  if (target?.back && stamp(target.id) === target.stamp) target.back();
  else if (!target?.back) view?.focus();
}

function handleChanges(next) {
  const id = handleTarget?.id;
  if (!id || stamp(id) !== handleTarget.stamp || pageConcealed(id)) return { error: true, message: changedItem };
  const pages = pageCatalog();
  const result = JSON.parse(propagateHandle(JSON.stringify(pages), pages.findIndex(page => page.id === id), next));
  if (result.edits?.some(edit => edit.id !== state.active && pageProtected(edit.id))) {
    return { error: true, message: "A password-protected page would change. Nothing was renamed." };
  }
  if (pages.some(page => page.locked) && !result.error) result.blurb += " Locked pages can’t be checked or updated.";
  return result;
}

function previewHandle(next) {
  const current = state.handles.get(handleTarget?.id) || "";
  if (!next || next.toLowerCase() === current.toLowerCase()) {
    el.handleNote.textContent = "";
    el.handleNote.classList.remove("handle-error");
    return;
  }
  let result;
  try {
    result = handleChanges(next);
  } catch {
    return;
  }
  el.handleNote.textContent = result.message || result.blurb || "";
  el.handleNote.classList.toggle("handle-error", !!result.error);
}

function commitHandle() {
  const next = el.handleInput.value;
  const result = handleChanges(next);
  if (result.error) {
    el.handleNote.textContent = result.message;
    el.handleNote.classList.add("handle-error");
    el.handleInput.focus();
    return;
  }
  const target = handleTarget;
  closeHandleDialog(false);
  applyEdits(result.edits, result.blurb);
  if (target.back) target.back();
  else view.focus();
}

el.handleInput?.addEventListener("input", () => previewHandle(el.handleInput.value.trim()));
el.handleInput?.addEventListener("keydown", (event) => {
  if (event.key === "Enter") {
    event.preventDefault();
    commitHandle();
  } else if (event.key === "Escape") {
    event.preventDefault();
    event.stopPropagation();
    closeHandleDialog();
  }
});
$("[data-handle-save]")?.addEventListener("click", commitHandle);
$("[data-handle-cancel]")?.addEventListener("click", closeHandleDialog);

$("[data-sync-move-yes]")?.addEventListener("click", commitSyncMove);
$("[data-sync-move-no]")?.addEventListener("click", closeSyncMove);
$("[data-confirm-yes]")?.addEventListener("click", () => {
  const mode = el.confirm.dataset.mode;
  if (["save-linked", "desktop", "connect"].includes(mode)) {
    el.confirm.hidden = true;
    return acceptSources(mode);
  }
  if (mode === "discard") {
    el.confirm.hidden = true;
    if (state.active !== "shared" || !state.shared) return;
    state.shared.text = state.shared.original;
    rememberSharedDraft();
    return deleteSheet();
  }
  if (mode !== "update") return commitDelete();
  el.confirm.hidden = true;
  if (state.active !== "shared" || !state.shared) return;
  saveShared();
  applyUpdate();
});
$("[data-confirm-no]")?.addEventListener("click", cancelQuestion);
$("[data-save-draft]").addEventListener("click", () => {
  el.confirm.hidden = true;
  action("save-shared");
});
$("[data-pick-keep]")?.addEventListener("click", () => choosePick(false));
$("[data-pick-other]")?.addEventListener("click", () => choosePick(true));

// ---------------------------------------------------------------------------------
// Export and import: plain .txt files in a .zip, like the desktop app's sheets folder.

function folderLockState(id) {
  const cover = coveringLock(state.tree, id);
  if (!cover) return "none";
  if (cover.id !== id) return "covered";
  return folderKeys.has(id) ? "open" : "closed";
}

function exportZip() {
  flushSave();
  const version = document.querySelector('meta[name="omacus-version"]')?.content || "";
  const pages = [];
  for (const id of state.order) {
    pages.push({ id, text: state.texts.get(id) ?? "" });
  }
  const bytes = zipBytes(backupEntries({
    version,
    library: {
      order: state.order,
      active: state.active,
      tree: state.tree,
      handles: Object.fromEntries(state.handles),
    },
    settings,
    trash: loadTrash(),
    pages,
  }));
  const blob = new Blob([bytes], { type: "application/zip" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = "omacus-backup.zip";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  const locked = pages.filter((page) => isLock(page.text)).length;
  let note = `Exported everything (${pages.length} page${pages.length === 1 ? "" : "s"}).`;
  if (locked) note += " Locked pages stay locked in the file.";
  toast(note);
}

function applyMerged(merged) {
  for (const page of merged.pages) {
    if (!state.texts.has(page.id)) {
      state.texts.set(page.id, page.text);
      store.set("page:" + page.id, page.text);
    }
  }
  state.tree = merged.tree;
  syncOrder();
  if (!state.order.includes(state.active)) state.active = state.order[0] ?? null;
  saveIndex();
  if (merged.trash?.length && !loadTrash().length) saveTrash(merged.trash);
  if (merged.settings) {
    const before = JSON.stringify(settings);
    if (merged.settings.theme && settings.theme === "auto") settings.theme = merged.settings.theme;
    if (settings.hideAnswers == null && merged.settings.hideAnswers != null) settings.hideAnswers = !!merged.settings.hideAnswers;
    if (settings.lockMinutes == null && merged.settings.lockMinutes != null) settings.lockMinutes = merged.settings.lockMinutes;
    if (JSON.stringify(settings) !== before) {
      saveSettings();
      applySettings();
    }
  }
}

el.importInput.addEventListener("change", async () => {
  let count = 0;
  for (const file of el.importInput.files) {
    if (file.name.toLowerCase().endsWith(".zip")) {
      const entries = await unzipNamed(file);
      const backup = parseBackup(entries);
      if (backup) {
        const merged = mergeBackup({
          pages: [...state.texts].map(([id, text]) => ({ id, text })),
          tree: state.tree,
          trash: loadTrash(),
          settings,
        }, backup);
        applyMerged(merged);
        count += merged.added.length;
        continue;
      }
      for (const entry of entries) {
        if (!entry.name.toLowerCase().endsWith(".txt")) continue;
        const text = entry.text;
        if (!state.order.some((id) => state.texts.get(id) === text)) {
          addSheet(text, { select: count === 0 });
          count++;
        }
      }
    } else {
      const text = await file.text();
      if (!state.order.some((id) => state.texts.get(id) === text)) {
        addSheet(text, { select: count === 0 });
        count++;
      }
    }
  }
  el.importInput.value = "";
  showSheet();
  toast(count ? `Imported ${count} page${count === 1 ? "" : "s"}.` : "Nothing new to import.");
});

// ---------------------------------------------------------------------------------
// Small things.

// Copy text that may still be on its way. Browsers (Safari above all) allow the
// clipboard only within the click, so the write starts now with the text to come.
async function copyLater(pending) {
  if (typeof ClipboardItem !== "undefined" && navigator.clipboard?.write) {
    try {
      const blob = pending.then((t) => new Blob([t], { type: "text/plain" }));
      await navigator.clipboard.write([new ClipboardItem({ "text/plain": blob })]);
      return true;
    } catch {}
  }
  return copy(await pending);
}

async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const t = document.createElement("textarea");
    t.value = text;
    (pageDecision() || document.body).append(t);
    t.select();
    try {
      return document.execCommand("copy");
    } catch {
      return false;
    } finally {
      t.remove();
    }
  }
}

function swatchOr(color) {
  if (!color) return null;
  const swatch = document.createElement("span");
  swatch.className = "swatch";
  swatch.style.background = color;
  return swatch;
}

function answerLabel(display) {
  const b = document.createElement("b");
  if (display.length > 24 && display.includes(",")) {
    const groups = display.split(",");
    b.append(groups.shift());
    for (const group of groups) b.append(",", document.createElement("wbr"), group);
  } else b.textContent = display;
  return b;
}

function copiedMessage(value) {
  const span = document.createElement("span");
  span.append("Copied ");
  span.append(answerLabel(value));
  return span;
}

function desktopMissing() {
  const span = document.createElement("span");
  span.append("Nothing opened it. ");
  const link = document.createElement("a");
  link.href = "https://omacus.com/download/";
  link.textContent = "Get Omacus";
  span.append(link);
  const small = document.createElement("small");
  small.textContent = " (0.1.10 or newer opens links)";
  span.append(small);
  return span;
}

let toastTimer = 0;
function toast(message, undo, ms) {
  const span = document.createElement("span");
  if (typeof message === "string") span.textContent = message;
  else span.append(message);
  el.toast.replaceChildren(span);
  if (undo) {
    const b = document.createElement("button");
    b.textContent = undo.label;
    b.addEventListener("click", () => {
      el.toast.hidden = true;
      undo.run();
    });
    el.toast.append(b);
  }
  el.toast.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (el.toast.hidden = true), ms ?? (undo ? 6000 : 3200));
}

// ---------------------------------------------------------------------------------
// Offline and installable: a service worker caches the app. The first time, a banner
// says it can be installed: an Install button where the browser offers one, and the
// Add to Home Screen steps on iPhone and iPad, which have no install prompt.

const INSTALL_DISMISSED = "install-dismissed";
let installPrompt = null;

function ios() {
  return /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
}

function showInstall() {
  const banner = $("[data-install-banner]");
  const dismissed = store.get(INSTALL_DISMISSED) === "1";
  const host = $("[data-install-text]");
  host.replaceChildren();
  let text = false;
  if (installPrompt) {
    const b = document.createElement("b");
    b.textContent = "Install Omacus. ";
    host.append(b, "It opens in its own window and works offline.");
    text = true;
  } else if (ios()) {
    const lead = document.createElement("b");
    lead.textContent = "Install Omacus: ";
    const step = document.createElement("b");
    step.textContent = "Add to Home Screen";
    host.append(lead, "tap ", shareIcon(), " then ", step, ". It works offline, like an app, and Safari keeps your pages.");
    text = true;
  }
  banner.hidden = EMBED || dismissed || standalone() || !text || state.active === "shared";
  $("[data-action=install]", banner).hidden = !installPrompt;
}

function dismissInstall() {
  store.set(INSTALL_DISMISSED, "1");
  $("[data-install-banner]").hidden = true;
}

addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  installPrompt = e;
  $("[data-install]").hidden = false;
  showInstall();
});
addEventListener("appinstalled", () => {
  installPrompt = null;
  $("[data-install]").hidden = true;
  $("[data-install-banner]").hidden = true;
  toast("Installed. Omacus now opens like an app and works offline.");
});

function standalone() {
  return matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
}

// The keyboard covers the bottom of the page on an iPhone without resizing
// it. What it covers is the gap under the visual viewport. The toast rises
// by that much, so Undo is not behind the keys.
// It also slides the page up to show the caret. --vv-top is how far, so the
// bar and the page move back down to where the screen is looking. Together
// the two keep the whole app inside what is visible: the bar at the top, and
// the last line of the page just above the keys.
let keyboardHeight = 0;

function revealCaret() {
  if (!view.hasFocus) return;
  view.requestMeasure({
    key: revealCaret,
    read(view) {
      const box = view.scrollDOM.getBoundingClientRect();
      const caret = view.coordsAtPos(view.state.selection.main.head, -1);
      if (!caret) return 0;
      const row = view.contentDOM.querySelector(".math-active")?.getBoundingClientRect();
      const target = row && row.height <= box.height ? row : caret;
      if (target.top < box.top) return Math.floor(target.top - box.top);
      if (target.bottom > box.bottom) return Math.ceil(target.bottom - box.bottom);
      return 0;
    },
    write(delta, view) {
      if (delta && view.hasFocus) view.scrollDOM.scrollTop += delta;
    },
  });
}

function noteKeyboard() {
  const vv = window.visualViewport;
  // A pinch-zoom also shrinks the visual viewport. That is not a keyboard.
  const plain = vv && Math.abs(vv.scale - 1) < 0.01;
  const top = plain ? Math.max(0, Math.round(vv.offsetTop)) : 0;
  const lost = plain ? Math.max(0, Math.round(window.innerHeight - vv.height)) : 0;
  const covered = Math.max(0, lost - top);
  document.documentElement.style.setProperty("--vv-top", `${top}px`);
  document.body.style.setProperty("--kb", `${covered}px`);
  const up = lost > 80;
  el.page.classList.toggle("kb-up", up);
  if (up && !keyboardHeight) paintLineTools(view.state);
  if (up && lost !== keyboardHeight) revealCaret();
  keyboardHeight = up ? lost : 0;
}

function noteSegments() {
  const segments = window.viewport?.segments ?? window.visualViewport?.segments;
  const root = document.documentElement;
  delete root.dataset.panels;
  if (segments?.length !== 2) return;
  const [a, b] = Array.from(segments).sort((a, b) => a.top - b.top || a.left - b.left);
  if (a.right < b.left) {
    root.dataset.panels = "book";
    root.style.setProperty("--panel-left", `${a.right}px`);
    root.style.setProperty("--panel-right", `${b.left}px`);
  } else if (a.bottom < b.top) {
    root.dataset.panels = "stacked";
    root.style.setProperty("--panel-bottom", `${a.bottom}px`);
  }
}

// The unfolded Home Screen can extend under the camera or end at the native
// status strip. On the Duo the full landscape viewport is about 951 by 669.
// When iOS reserves the right strip, the app's landscape viewport is narrower.
function noteIsland() {
  const { innerWidth: width, innerHeight: height } = window;
  const unfolded = /iPhone/.test(navigator.userAgent) && standalone() &&
    Math.min(width, height) >= 600;
  const root = document.documentElement;
  if (!unfolded || (width > height && width / height < 1.35)) {
    root.removeAttribute("data-island");
  } else {
    root.setAttribute("data-island", width > height ? "wide" : "tall");
  }
}

if (window.visualViewport) {
  visualViewport.addEventListener("resize", noteKeyboard);
  visualViewport.addEventListener("scroll", noteKeyboard);
  noteKeyboard();
}
for (const axis of ["horizontal", "vertical"]) {
  matchMedia(`(${axis}-viewport-segments: 2)`).addEventListener("change", noteSegments);
}
addEventListener("resize", noteSegments);
noteSegments();
new ResizeObserver(revealCaret).observe(view.scrollDOM);
addEventListener("resize", noteIsland);
noteIsland();

let settleSync = async () => {};

const updateShortcut = $("[data-open-update]");
const checkButton = $("[data-check-update]");
const reloadButton = $("[data-settings-reload]");
const laterButton = $("[data-update-later]");
let offeredWorker;

function describeUpdate() {
  $("[data-update-platform]").textContent = standalone() ? "Installed web app" : "Web app";
  if (!offeredWorker) return;
  $("[data-update-note]").textContent = dirtyShared()
    ? "You’ve edited a shared page. Reload will ask before saving a copy."
    : "Reload when you’re ready. Omacus saves your changes in this browser first.";
}

function updateStatus(text, error = false) {
  const status = $("[data-update-status]");
  status.hidden = !text;
  status.textContent = text;
  status.classList.toggle("error", error);
}

function offerUpdate(worker) {
  if (!navigator.serviceWorker.controller || !worker || worker === offeredWorker) return;
  offeredWorker = worker;
  updateShortcut.hidden = false;
  updateShortcut.classList.remove("quiet");
  $("#summary-updates").textContent = "Update ready";
  $('[data-settings-tab="updates"]').classList.add("ready");
  const title = $("[data-update-title]");
  const notes = $("[data-update-notes-title]");
  const highlights = $("[data-update-highlights]");
  const link = $("[data-release-notes]");
  title.textContent = "An update is ready";
  notes.textContent = "What’s new";
  highlights.hidden = true;
  link.hash = "";
  describeUpdate();
  updateStatus("");
  reloadButton.hidden = laterButton.hidden = false;
  if (document.activeElement === checkButton) laterButton.focus({ preventScroll: true });
  checkButton.hidden = true;
  const { port1, port2 } = new MessageChannel();
  const timeout = setTimeout(() => port1.close(), 3000);
  port1.onmessage = ({ data }) => {
    clearTimeout(timeout);
    port1.close();
    if (worker !== offeredWorker || typeof data?.version !== "string" ||
        !/^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(data.version)) return;
    title.textContent = `Omacus ${data.version} is ready`;
    notes.textContent = `What’s new in ${data.version}`;
    link.hash = `v${data.version}`;
    highlights.replaceChildren();
    if (!Array.isArray(data.highlights)) return;
    for (const text of data.highlights) {
      if (typeof text !== "string" || !text.trim()) continue;
      const item = document.createElement("li");
      item.textContent = text;
      highlights.append(item);
    }
    highlights.hidden = !highlights.childElementCount;
  };
  try {
    worker.postMessage({ type: "update-info" }, [port2]);
  } catch {
    clearTimeout(timeout);
    port1.close();
  }
}

updateShortcut.addEventListener("click", () => openSettings("updates"));
laterButton.addEventListener("click", () => {
  updateShortcut.classList.add("quiet");
  closeSettings();
});
reloadButton.addEventListener("click", () => {
  closeSettings();
  applyUpdate();
});

checkButton.addEventListener("click", async () => {
  checkButton.disabled = true;
  updateStatus("Checking for updates…");
  let timer = setTimeout(() => finish(false), 20000);
  function finish(ok) {
    if (!timer) return;
    clearTimeout(timer);
    timer = null;
    checkButton.disabled = false;
    if (offeredWorker) return;
    updateStatus(ok ? "No update is waiting." : "Couldn’t check for updates. Check your connection and try again.", !ok);
    checkButton.textContent = ok ? "Check again" : "Try again";
  }
  try {
    const reg = await navigator.serviceWorker?.getRegistration();
    if (!reg || !navigator.serviceWorker.controller) return finish(false);
    if (!reg.waiting && !reg.installing) await reg.update();
    if (reg.waiting) offerUpdate(reg.waiting);
    const installing = reg.installing;
    if (!installing) return finish(true);
    installing.addEventListener("statechange", () => finish(installing.state !== "redundant"), { once: true });
  } catch {
    finish(false);
  }
});

function watchUpdate(reg) {
  let controller = navigator.serviceWorker.controller;
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (controller) offerUpdate(navigator.serviceWorker.controller);
    controller = navigator.serviceWorker.controller;
  });
  const installed = (worker) => {
    worker?.addEventListener("statechange", () => {
      if (worker.state === "installed") offerUpdate(reg.waiting);
    });
  };
  reg.addEventListener("updatefound", () => installed(reg.installing));
  installed(reg.installing);
  if (reg.waiting) offerUpdate(reg.waiting);
}

function activateUpdate(waiting) {
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      waiting.removeEventListener("statechange", changed);
      resolve(waiting.state === "activated");
    };
    const changed = () => {
      if (waiting.state === "activated" || waiting.state === "redundant") done();
    };
    const timer = setTimeout(done, 8000);
    waiting.addEventListener("statechange", changed);
    waiting.postMessage({ type: "skip-waiting" });
  });
}

function stopReload(message, retry) {
  updateStatus(message, true);
  reloadButton.textContent = retry;
  updateShortcut.classList.remove("quiet");
  toast(message, { label: "Updates", run: () => openSettings("updates") }, 10000);
}

async function saveBeforeReload() {
  if (pendingSave && !await flushSave()) return false;
  for (const [key, write] of unconfirmed) {
    if (!write.failed || store.get(key) !== write.value) continue;
    if (write.value === null) store.remove(key);
    else store.set(key, write.value);
  }
  await storeDrained();
  return !unconfirmed.size;
}

async function applyUpdate() {
  if (!offeredWorker || reloadButton.disabled) return;
  if (dirtyShared()) {
    if (state.active !== "shared") select("shared");
    const sources = linkedSources(state.shared.text, pageCatalog(null)).names;
    el.confirmText.textContent = "Save a copy of this shared page before reloading?" + (sources
      ? ` Saving uses pages with matching handles. They may be unrelated and change the answers.\n\n${sources}` : "");
    el.confirm.dataset.mode = "update";
    confirmButton("Save and reload", false);
    el.confirm.hidden = false;
    $("[data-confirm-no]").focus();
    return;
  }
  reloadButton.disabled = true;
  updateStatus("Checking local changes…");
  const doc = view.state.doc;
  const shared = state.shared?.text;
  const page = state.active;
  const revision = editRevision;
  const target = offeredWorker;
  const changed = () => editRevision !== revision || state.active !== page || view.state.doc !== doc ||
    state.shared?.text !== shared || pendingSave;
  const review = () => stopReload("Your page changed. Review your edits before reloading.", "Save and reload");
  const notSaved = () => stopReload("Not saved. Check your browser’s storage and try again.", "Retry save and reload");
  const failed = () => stopReload("Couldn’t reload. Your page is still open.", "Try reloading again");
  try {
    if (!await saveBeforeReload().catch(() => false)) return notSaved();
    if (changed()) return review();
    try {
      await settleSync();
    } catch {
      // Pages stay in this browser. Reloading does not remove them.
    }
    const reg = await navigator.serviceWorker.getRegistration();
    if (changed()) return review();
    if (unconfirmed.size) return notSaved();
    if (!reg || (reg.waiting && reg.waiting !== target)) return failed();
    if (reg.waiting && !await activateUpdate(reg.waiting)) return failed();
    if (changed()) return review();
    if (unconfirmed.size) return notSaved();
    if (reg.active !== target) return failed();
    if (sharedCopyPending) forgetSharedDraft();
    location.reload();
  } catch {
    failed();
  } finally {
    reloadButton.disabled = false;
  }
}

const UPDATE_CHECK_MS = 30000;

async function lookForUpdate() {
  if (!("serviceWorker" in navigator)) return;
  const reg = await navigator.serviceWorker.getRegistration();
  if (!reg || reg.installing) return;
  if (reg.waiting) return offerUpdate(reg.waiting);
  try {
    const res = await fetch(new URL("version.json", document.baseURI), { cache: "no-store" });
    if (res.ok && (await res.json())?.version === APP_VERSION) return;
  } catch {
    // The worker check is the other way an open copy notices.
  }
  try { await reg.update(); } catch { /* Offline. The next open tries again. */ }
  if (reg.waiting) offerUpdate(reg.waiting);
}

async function goOffline() {
  if (!("serviceWorker" in navigator)) return;
  // Local previews serve files at fixed URLs, which the worker would keep serving
  // from its copy. There, remove any worker instead. `?sw=1` registers one anyway,
  // which is how an offline open is checked.
  const local = ["localhost", "127.0.0.1"].includes(location.hostname);
  if (local && !new URLSearchParams(location.search).has("sw")) {
    for (const reg of await navigator.serviceWorker.getRegistrations()) await reg.unregister();
    for (const key of await caches.keys()) await caches.delete(key);
    return;
  }
  try {
    const reg = await navigator.serviceWorker.register(scriptURL(new URL("sw.js", document.baseURI).href), { scope: "./" });
    // The first install takes over so this visit is enough for a later offline reload.
    // An update waits and offers Reload, after the open page has been saved.
    if (!navigator.serviceWorker.controller) {
      (reg.installing || reg.waiting)?.postMessage({ type: "skip-waiting" });
    }
    await navigator.serviceWorker.ready;
    watchUpdate(reg);
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") lookForUpdate();
    });
    window.addEventListener("focus", () => lookForUpdate());
    window.addEventListener("pageshow", () => lookForUpdate());
    setInterval(() => lookForUpdate(), UPDATE_CHECK_MS);
    lookForUpdate();
  } catch {
    // No offline support here (a private window, say); the app still works online.
  }
  showInstall();
}

// ---------------------------------------------------------------------------------
// Start.

function syncSnapshotPages() {
  const pages = [];
  for (const id of state.order) {
    if (!id || id === "shared" || !state.texts.has(id)) continue;
    pages.push([id, state.texts.get(id) ?? ""]);
  }
  return pages;
}

async function takeSyncSnapshot() {
  if (globalThis.__omacusBlank && state.texts.size === 0) {
    return { pages: [], doc: new Uint8Array() };
  }
  let saving;
  if (pendingSave) {
    applyingRemote = true;
    try {
      saving = flushSave();
    } finally {
      applyingRemote = false;
      // This save is the copy being sent. It is not a new edit.
      editDuringRemote = false;
    }
  }
  const folderDeletes = pendingFolderDeletes();
  let doc = docBytes && docBytes.length ? new Uint8Array(docBytes) : new Uint8Array();
  try {
    const structural = structuralState({
      tree: state.tree,
      handles: state.handles,
      trash: loadTrash(),
      settings,
      deletedFolders: Object.keys(folderDeletes),
      purgedTrash: loadPurged(SHARED_PURGES_KEY),
    });
    const next = docNoteState(doc, structural);
    if (next && next.length) {
      // Keep what was noted. Each change gets the next revision number, and
      // starting again from the older document gave a rename the number the
      // folder was made with. The other device then kept the old name.
      if (docBytes && docBytes.length && !docHeld && !sameBytes(next, docBytes)) {
        docBytes = next;
        docSaved = bytesToB64(next);
        Promise.resolve(store.set("library-doc", docSaved)).catch(() => {});
      }
      doc = next;
    }
  } catch {
    // An older engine still syncs the pages. The sidebar waits for this build.
  }
  const pages = syncSnapshotPages();
  if (saving && !await saving) throw new Error("The page could not be saved.");
  return { pages, doc, folderDeletes };
}

async function backupBeforeRemote() {
  const version = document.querySelector('meta[name="omacus-version"]')?.content || "";
  let index = {};
  try {
    index = JSON.parse(store.get("index") || "{}");
  } catch {
    index = {};
  }
  const zip = zipBytes(backupEntries({
    version,
    library: index,
    settings,
    trash: loadTrash(),
    pages: libraryPages(),
  }));
  const backup = bytesToB64(zip);
  if (!await store.set("sync-remote-backup", backup) || store.get("sync-remote-backup") !== backup) {
    throw new Error("The backup could not be saved.");
  }
}

function orderPagesLike(nodes, pages) {
  const rank = new Map();
  (pages || []).forEach((row, index) => {
    if (Array.isArray(row) && row[0] && !rank.has(row[0])) rank.set(row[0], index);
  });
  if (!rank.size) return nodes;
  const walk = (list) => {
    const pagesHere = [];
    const slots = (list || []).map((node) => {
      if (!node) return node;
      if (node.type === "folder") return { ...node, children: walk(node.children) };
      if (node.type === "page" && rank.has(node.id)) {
        pagesHere.push(node);
        return null;
      }
      return node;
    });
    pagesHere.sort((a, b) => rank.get(a.id) - rank.get(b.id));
    let at = 0;
    return slots.map((slot) => (slot === null ? pagesHere[at++] : slot));
  };
  return walk(nodes);
}

function forgetRemotePage(id) {
  const text = state.texts.get(id);
  if (text == null) return;
  if (!applyingRemote) dropDocPage(id);
  const trash = loadTrash().filter((item) => item.id !== id);
  trash.unshift({ id, text, handle: state.handles.get(id) || "" });
  saveTrash(trash);
  removeNode(state.tree, id);
  state.texts.delete(id);
  store.remove("page:" + id);
  store.remove("sheet:" + id);
  syncOrder();
  if (state.active === id) {
    state.active = state.order[0] ?? null;
    if (!state.active) addSheet("");
  }
  saveIndex();
  renderSidebar({ keepPlace: true });
  if (state.active) showSheet({ keepPlace: true });
}

// Text typed after sync read a page is in neither copy sync merged. Fold it
// into the merged page. `before` is the text sync read, `mine` is the page now,
// and `theirs` is the merged copy.
function foldTyped(batch, id, before, mine, theirs) {
  if (!batch || theirs === before || isLock(before) || isLock(mine) || isLock(theirs)) return mine;
  try {
    return batch.foldTyped(id, before, mine, theirs);
  } catch {
    return mine;
  }
}

// The open page changed underneath the editor. Only the part that differs is
// replaced, so the cursor, the selection, and undo stay where they were.
let remoteEdit = false;

function refreshOpenEditor() {
  if (!patchOpenEditor()) showSheet({ keepPlace: true });
}

// False when the open page cannot be patched in place and has to be shown again.
function patchOpenEditor() {
  const id = state.active;
  if (!view || !id || id === "shared" || shownId !== id || pageConcealed(id)) return false;
  const next = shownPlain(id);
  const now = view.state.doc.toString();
  if (now === next) return true;
  const span = changedSpan(now, next);
  const spec = { changes: { from: span.from, to: span.to, insert: span.insert } };
  try {
    const quiet = view.state.update({}).constructor.addToHistory;
    if (quiet) spec.annotations = quiet.of(false);
  } catch {
    // The change still lands. Undo then steps over it like a typed one.
  }
  remoteEdit = true;
  try {
    view.dispatch(spec);
  } catch {
    return false;
  } finally {
    remoteEdit = false;
  }
  return true;
}

async function applyRemoteLibrary(nextDoc, pages, basePages, localIds, removed) {
  await backupBeforeRemote();
  applyingRemote = true;
  let typed = false;
  try {
    for (const id of removed) forgetRemotePage(id);
    const before = new Map();
    for (const row of basePages || []) {
      if (Array.isArray(row) && row[0]) before.set(row[0], String(row[1] ?? ""));
    }
    // `nextDoc` is already the merged document. Folding it into the copy
    // already on this device would put a deleted line back.
    let doc = nextDoc && nextDoc.length ? nextDoc : (docBytes && docBytes.length ? docBytes : null);
    const stay = new Set(localIds.filter((id) => state.texts.has(id)));
    const activeBefore = state.active && state.active !== "shared" ? (state.texts.get(state.active) ?? "") : null;
    const batch = doc?.length ? docBatch(doc) : null;
    try {
      for (const id of removed) batch?.remove(id);
      for (const [id, text] of pages) {
        if (!id || id === "shared") continue;
        if (stay.has(id) && state.texts.has(id)) continue;
        let body = typeof text === "string" ? text : "";
        const mine = state.texts.get(id);
        if (mine != null && before.has(id) && mine !== before.get(id) && mine !== body) {
          typed = true;
          body = foldTyped(batch, id, before.get(id), mine, body);
        }
        if (batch && !isLock(body)) {
          try {
            batch.apply(id, body);
          } catch {
            // The page text is still kept below.
          }
        }
        if (!state.texts.has(id)) {
          state.texts.set(id, body);
          if (!pageIds(state.tree).includes(id)) state.tree.push({ type: "page", id });
          const taken = new Set([...state.handles.values()].map((handle) => handle.toLowerCase()));
          if (!state.handles.has(id)) state.handles.set(id, allocateHandle(heading(body), taken));
        } else if ((state.texts.get(id) ?? "") !== body) {
          state.texts.set(id, body);
          if (plains.has(id) && !isLock(body)) plains.set(id, body);
        }
      }
      doc = batch?.save() ?? doc;
    } finally {
      batch?.free();
    }
    // Nothing has waited since the pages were read above. The editor still
    // shows the open page as it was, and the next key pressed would save that
    // older text over the merged page. Show the merged page first.
    patchOpenEditor();
    refreshLinkedAnswers();
    if (doc && doc.length) {
      docBytes = doc;
      const encoded = bytesToB64(doc);
      docSaved = encoded;
      if (!await store.set("library-doc", encoded)) throw new Error("The pages could not be saved.");
    }
    for (const [id, text] of state.texts) {
      if (id && id !== "shared" && !await store.set("page:" + id, text ?? "")) {
        throw new Error("The page could not be saved.");
      }
    }
    let present = "";
    try {
      present = docState(docBytes) || "";
    } catch {
      present = "";
    }
    if (present) {
      const shared = JSON.parse(present);
      rememberSharedPurges(shared.purgedTrash || []);
      const applied = applyPresent({
        tree: state.tree,
        handles: state.handles,
        trash: loadTrash(),
      }, shared, [...pages, ...stay], Object.keys(pendingFolderDeletes()), [...loadPurged(), ...loadPurged(SHARED_PURGES_KEY)]);
      state.tree = applied.tree;
      forgetPurged(pageIds(state.tree));
      state.handles = applied.handles instanceof Map ? applied.handles : new Map();
      saveTrash(applied.trash);
      if (preview && !applied.trash.some((item) => item.id === preview.id)) clearPreview();
      for (const item of applied.trash) {
        if (!item.id) continue;
        state.texts.delete(item.id);
        store.remove("page:" + item.id);
        store.remove("sheet:" + item.id);
      }
      applySharedPrefs(applied.prefs);
    } else {
      state.tree = orderPagesLike(state.tree, pages);
    }
    syncOrder();
    if (state.active !== "shared" && !state.order.includes(state.active)) state.active = state.order[0] ?? state.active;
    saveIndex();
    refreshLinkedAnswers();
    await storeDrained();
    renderSidebar({ keepPlace: true });
    const activeAfter = state.active && state.active !== "shared" ? (state.texts.get(state.active) ?? "") : null;
    if (activeBefore !== activeAfter && state.active && state.active !== "shared") refreshOpenEditor();
    showDocConflicts();
  } finally {
    applyingRemote = false;
    globalThis.__omacusBlank = false;
    if (typed || editDuringRemote) {
      editDuringRemote = false;
      syncTouched();
    }
  }
}

async function compileEngine() {
  const response = await fetch(WASM);
  if (!response.ok) throw new Error(`Could not load the engine (${response.status})`);
  if (WebAssembly.compileStreaming && response.headers.get("Content-Type") === "application/wasm") {
    return WebAssembly.compileStreaming(response);
  }
  return WebAssembly.compile(await response.arrayBuffer());
}

async function start() {
  setPagesReady(false);
  [engineModule] = await Promise.all([compileEngine(), storeReady()]);
  applySide();
  settings = loadSettings();
  applySettings();
  const persistNote = $("[data-persist-note]");
  if (persistNote) persistNote.hidden = EMBED || persistGranted();
  showBuildHash();
  if (!EMBED) showInstall();
  if (EMBED) {
    el.page.classList.add("embed");
    const open = $("[data-embed-open]");
    open.hidden = false;
    // Carry the edits along to the full app.
    open.addEventListener("click", () => (open.href = sharePageUrl(shareEncode(currentText()))));
  } else {
    load();
    // A joined proof starts empty. The example pages would be a second library.
    // The usual checks use the same test store and still need those examples.
    if (document.documentElement.dataset.syncBlank !== "1") {
      const action = seedAction({
        pages: state.order.length,
        seeded: librarySeeded,
        trash: loadTrash().length,
      });
      if (action === "welcome-mark" || action === "mark") librarySeeded = true;
      if (action === "examples") installLibrary(freshLibrary(WELCOME));
      else if (action === "welcome" || action === "welcome-mark") addSheet(WELCOME);
      else if (action === "mark") saveIndex();
    } else {
      librarySeeded = true;
      saveIndex();
    }
  }
  await init({ module_or_path: engineModule });
  try {
    document.documentElement.dataset.wasmVersion = appVersion();
  } catch {
    // The shell version above is the copy this page is running.
  }
  engineReady = true;
  calc = new Calc();
  setRates(JSON.stringify(FALLBACK_RATES));
  if (!EMBED) await ensureLibraryDoc();
  if (typeof Worker !== "undefined") startWorker();
  const link = await openShared();
  if (state.active !== "shared") showSheet();
  el.host.append(view.dom);
  el.loading.remove();
  setPagesReady(true);
  addEventListener("hashchange", openShared);
  const params = new URLSearchParams(location.search);
  const openingSync = link === "sync" || ["1", "setup"].includes(params.get("sync")) || params.has("syncCard");
  if (!openingSync && matchMedia("(min-width: 761px)").matches && typeOnOpen() &&
      document.activeElement === document.body && el.settings.hidden && !nestedDialogOpen()) {
    if (el.gate.hidden) view.focus();
    else el.gatePassword?.focus();
  }
  loadRates();
  if (!EMBED) goOffline();
  if (!EMBED) {
    const syncTest = document.documentElement.dataset.syncTest === "1";
    await mountSync({
      syncTest,
      openSettings: (tab) => openSettings(tab),
      closeSettings: () => closeSettings(),
      snapshot: takeSyncSnapshot,
      pageStatus: syncPageStatus,
      onPageWrite: fn => { refreshPageStatus = fn; },
      acknowledgeFolderDeletes,
      apply: applyRemoteLibrary,
      bytesToB64,
      b64ToBytes,
      docUnion,
      storeGet: (key) => store.get(key),
      storeSet: (key, value) => store.set(key, value),
      storeRemove: (key) => store.remove(key),
      onEdit: (fn) => {
        syncTouched = fn;
      },
      onDelete: (fn) => {
        syncDeleted = fn;
      },
      onRestore: (fn) => {
        syncRestored = fn;
      },
      forget: forgetRemotePage,
      noteOpened: noteDeviceOpened,
      opened: devicesOpened,
      settle: (fn) => {
        settleSync = fn;
      },
      setSyncPlaces,
    });
  }
}

start().catch((e) => {
  console.error(e);
  if (typeof globalThis.omacusShowStored === "function") globalThis.omacusShowStored();
  else if (el.loading) el.loading.textContent = "Omacus couldn't start. Your pages are still in this browser.";
});
