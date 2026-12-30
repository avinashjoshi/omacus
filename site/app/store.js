// Pages, settings, and cached exchange rates. IndexedDB is the store. localStorage
// is where older versions kept the same keys, and the fallback when IndexedDB is
// missing or the browser will not grant persistent storage. The old copy is not
// removed until the new one has been read back.

function syncTest() {
  try {
    if (typeof document !== "undefined" && document.documentElement?.dataset?.syncTest === "1") return true;
  } catch {
    // The published app keeps its own store.
  }
  return false;
}

const DB_NAME = syncTest() ? "omacus-sync-test" : "omacus";
const STORE = "kv";
export const PREFIX = syncTest() ? "omacus-sync-test:" : "omacus:";
export const CHANNEL = syncTest() ? "omacus-sync-test" : "omacus";
export const RESET_NOTICE = `${CHANNEL}-reset`;
const PENDING = `${CHANNEL}-pending:`;

const memory = new Map();
let db = null;
let useIdb = false;
let hydrated = false;
let mirror = true;
let persistOk = false;
const writes = new Set();
let channel = null;
let resetting = false;
let resetNotice = readResetNotice();

function readResetNotice() {
  try { return localStorage.getItem(RESET_NOTICE); } catch { return null; }
}

function canWrite() {
  return !resetting && readResetNotice() === resetNotice;
}
// Other tabs listen on their own channel. A write must not look like someone else's.
export const selfTab = Math.random().toString(36).slice(2);

function pageChannel() {
  if (channel || typeof window === "undefined" || typeof BroadcastChannel === "undefined") return channel;
  try {
    channel = new BroadcastChannel(CHANNEL);
  } catch {
    channel = null;
  }
  return channel;
}

export function persistGranted() {
  return persistOk;
}

export function ready() {
  return hydrate();
}

let hydrateOnce = null;
function hydrate() {
  if (!hydrateOnce) hydrateOnce = openAndImport();
  return hydrateOnce;
}

async function openAndImport() {
  try {
    db = await openDb();
    useIdb = true;
    for (const [key, value] of await idbAll(db)) {
      if (!memory.has(key)) memory.set(key, String(value));
    }
  } catch {
    useIdb = false;
    db = null;
  }
  const { imported, pending } = readLocal();
  if (pending.size) await restorePending(pending, imported);
  const hadPages = [...memory.keys()].some((key) => key.startsWith("page:"));
  for (const [key, value] of imported) {
    if (key === "index") continue;
    if (!memory.has(key)) {
      memory.set(key, value);
      if (useIdb) await confirmPut(db, key, value);
    }
  }
  const localIndex = imported.get("index");
  if (localIndex != null) {
    const existing = memory.has("index") ? memory.get("index") : null;
    const next = existing == null || !hadPages ? localIndex : mergeIndex(existing, localIndex);
    if (memory.get("index") !== next) {
      memory.set("index", next);
      if (useIdb) await confirmPut(db, "index", next);
    }
  }
  await migrateSheetKeys();
  hydrated = true;
  await requestPersist();
}

async function migrateSheetKeys() {
  for (const key of [...memory.keys()]) {
    if (!key.startsWith("sheet:")) continue;
    const id = "page:" + key.slice("sheet:".length);
    if (!memory.has(id)) {
      const value = memory.get(key);
      memory.set(id, value);
      if (useIdb && db) {
        const ok = await confirmPut(db, id, value);
        if (!ok) continue;
      }
    }
    memory.delete(key);
    if (useIdb && db) await idbDelete(db, key);
    try {
      localStorage.removeItem(PREFIX + key);
    } catch {
      // The page: copy is already confirmed. A leftover sheet: key is the old name.
    }
  }
}

export async function requestPersist() {
  try {
    persistOk = (await navigator.storage?.persist?.()) === true;
  } catch {
    persistOk = false;
  }
  // Denied, or the browser has no persistent-storage API: keep a localStorage
  // mirror so IndexedDB is not the only copy.
  mirror = !persistOk;
  return persistOk;
}

function readLocal() {
  const imported = new Map();
  const pending = new Map();
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const full = localStorage.key(i);
      if (full?.startsWith(PENDING)) {
        pending.set(full.slice(PENDING.length), localStorage.getItem(full));
        continue;
      }
      if (!full?.startsWith(PREFIX) || full === PREFIX + "migrated") continue;
      const value = localStorage.getItem(full);
      if (typeof value === "string") imported.set(full.slice(PREFIX.length), value);
    }
  } catch {
    // Private mode, or storage turned off. IndexedDB may still be available.
  }
  return { imported, pending };
}

async function restorePending(pending, imported) {
  await Promise.all([...pending].map(async ([key, token]) => {
    const value = token?.startsWith("remove:") ? null : imported.get(key);
    if (value !== null && (!token?.startsWith("put:") || value === undefined)) return;
    imported.delete(key);
    adopt(key, value);
    if (!useIdb || !canWrite()) return;
    const ok = value === null ? await idbDelete(db, key) : await confirmPut(db, key, value);
    if (ok) clearPending(key, token);
  }));
}

export function get(key) {
  if (memory.has(key)) return memory.get(key);
  if (hydrated) return null;
  try {
    return localStorage.getItem(PREFIX + key);
  } catch {
    return null;
  }
}

export function keys() {
  if (!hydrated) {
    try {
      for (let i = 0; i < localStorage.length; i++) {
        const full = localStorage.key(i);
        if (full?.startsWith(PREFIX)) memory.set(full.slice(PREFIX.length), localStorage.getItem(full));
      }
    } catch {
      // Fall through to whatever is already in memory.
    }
  }
  return [...memory.keys()];
}

export function adopt(key, value) {
  if (value == null) memory.delete(key);
  else memory.set(key, value);
}

function track(job) {
  writes.add(job);
  const done = () => writes.delete(job);
  job.then(done, done);
  return job;
}

let sequence = 0;
function markPending(key, action) {
  localStorage.setItem(PENDING + key, `${action}:${selfTab}:${++sequence}`);
}

function pendingToken(key) {
  try { return localStorage.getItem(PENDING + key); } catch { return null; }
}

function clearPending(key, token) {
  if (!token || pendingToken(key) !== token) return;
  try { localStorage.removeItem(PENDING + key); } catch {}
}

export function set(key, value) {
  if (!canWrite()) return Promise.resolve(false);
  memory.set(key, value);
  const job = track(writeThrough(key, value));
  return job;
}

async function writeThrough(key, value) {
  const prior = pendingToken(key);
  const idbOk = useIdb && db && await confirmPut(db, key, value);
  if (!canWrite()) return false;
  if (idbOk) clearPending(key, prior);
  if (memory.get(key) !== value) return idbOk;
  let localOk = false;
  if (mirror || !idbOk) {
    try {
      localStorage.setItem(PREFIX + key, value);
      if (!idbOk) markPending(key, "put");
      localOk = true;
    } catch {
      localOk = false;
    }
  }
  if (!localOk && idbOk) {
    try {
      pageChannel()?.postMessage({ key, value, tab: selfTab });
    } catch {
      // Another tab will not hear this write. This tab's copy is in IndexedDB.
    }
  }
  if (!idbOk && !localOk) throw new Error("storage");
  return true;
}

export function remove(key) {
  if (!canWrite()) return Promise.resolve(false);
  memory.delete(key);
  const dropped = track(dropThrough(key));
  try {
    localStorage.removeItem(PREFIX + key);
  } catch {
    // The in-memory copy is already gone.
  }
  try {
    pageChannel()?.postMessage({ key, value: null, tab: selfTab });
  } catch {
    // See writeThrough.
  }
  return dropped;
}

async function dropThrough(key) {
  const prior = pendingToken(key);
  const ok = useIdb && db && await idbDelete(db, key);
  if (ok) clearPending(key, prior);
  if (ok || !canWrite() || memory.has(key)) return ok;
  try {
    markPending(key, "remove");
    return true;
  } catch {
    return false;
  }
}

export async function reset() {
  if (!canWrite()) throw new Error("A reset is already in progress.");
  resetting = true;
  const notice = `${selfTab}-${Date.now()}`;
  try {
    localStorage.setItem(RESET_NOTICE, `pending-${notice}`);
  } catch {
    // IndexedDB and the tab channel can still be available.
  }
  try {
    await Promise.allSettled([...writes]);
    if (db) {
      await new Promise((resolve, reject) => {
        const tx = db.transaction(STORE, "readwrite");
        tx.objectStore(STORE).clear();
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error);
      });
    }
    const { imported, pending } = readLocal();
    for (const key of imported.keys()) localStorage.removeItem(PREFIX + key);
    for (const key of pending.keys()) localStorage.removeItem(PENDING + key);
    memory.clear();
  } catch (error) {
    resetting = false;
    throw error;
  } finally {
    try {
      localStorage.setItem(RESET_NOTICE, notice);
      resetNotice = notice;
    } catch {
      // The channel is the fallback for tabs with no localStorage.
    }
    pageChannel()?.postMessage({ reset: true, tab: selfTab });
  }
}

export function drained() {
  return Promise.all([...writes]).then(() => {});
}

// Copy `entries` ([full localStorage key, value]) into this origin. A key that
// already has a value is left alone, except the page index, which gains any
// pages the sender has and this origin does not. Returns true only after every
// new value has been read back.
export async function acceptEntries(entries) {
  if (!Array.isArray(entries)) return false;
  let database = db;
  if (!database) {
    try {
      database = await openDb();
      db = database;
      useIdb = true;
    } catch {
      return false;
    }
  }
  const rows = [];
  for (const row of entries) {
    if (!Array.isArray(row) || row.length !== 2) return false;
    const [full, value] = row;
    if (typeof full !== "string" || !full.startsWith(PREFIX) || full === PREFIX + "migrated") continue;
    if (typeof value !== "string") return false;
    rows.push([full.slice(PREFIX.length), value]);
  }
  const before = await idbAll(database);
  const hadPages = before.some(([key]) => key.startsWith("page:"));
  const have = new Map(before);
  for (const [key, value] of rows) {
    if (key === "index") continue;
    if (have.has(key)) continue;
    if (!(await confirmPut(database, key, value))) return false;
    have.set(key, value);
    memory.set(key, value);
  }
  const incomingIndex = rows.find(([key]) => key === "index");
  if (incomingIndex) {
    const existing = have.get("index");
    const next = existing == null || !hadPages ? incomingIndex[1] : mergeIndex(existing, incomingIndex[1]);
    if (have.get("index") !== next) {
      if (!(await confirmPut(database, "index", next))) return false;
      memory.set("index", next);
    }
  }
  return true;
}

export function mergeIndex(existingRaw, incomingRaw) {
  const existing = parseIndex(existingRaw);
  const incoming = parseIndex(incomingRaw);
  const tree = Array.isArray(existing.tree) ? existing.tree.map(cloneNode) : [];
  const have = new Set(pagesIn(tree));
  for (const id of pagesIn(incoming.tree)) {
    if (!have.has(id)) {
      tree.push({ type: "page", id });
      have.add(id);
    }
  }
  for (const id of [...(existing.order || []), ...(incoming.order || [])]) {
    if (typeof id === "string" && id && !have.has(id)) {
      tree.push({ type: "page", id });
      have.add(id);
    }
  }
  const handles = { ...(incoming.handles || {}), ...(existing.handles || {}) };
  const order = pagesIn(tree);
  const active = order.includes(existing.active) ? existing.active : order.includes(incoming.active) ? incoming.active : order[0] ?? null;
  return JSON.stringify({ order, active, tree, handles });
}

function parseIndex(raw) {
  try {
    const value = JSON.parse(raw);
    return value && typeof value === "object" ? value : {};
  } catch {
    return {};
  }
}

function cloneNode(node) {
  if (!node || typeof node !== "object") return node;
  if (node.type === "folder") return { ...node, children: (node.children || []).map(cloneNode) };
  return { ...node };
}

function pagesIn(tree, out = []) {
  for (const node of tree || []) {
    if (node?.type === "page" && typeof node.id === "string") out.push(node.id);
    else if (node?.type === "folder") pagesIn(node.children, out);
  }
  return out;
}

function openDb() {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    req.onupgradeneeded = () => {
      const database = req.result;
      if (!database.objectStoreNames.contains(STORE)) database.createObjectStore(STORE);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

function confirmPut(database, key, value) {
  return new Promise((resolve) => {
    try {
      const tx = database.transaction(STORE, "readwrite");
      const store = tx.objectStore(STORE);
      store.put(value, key);
      const read = store.get(key);
      tx.oncomplete = () => resolve(read.result === value);
      tx.onerror = () => resolve(false);
      tx.onabort = () => resolve(false);
    } catch {
      resolve(false);
    }
  });
}

function idbDelete(database, key) {
  return new Promise((resolve) => {
    try {
      const tx = database.transaction(STORE, "readwrite");
      tx.objectStore(STORE).delete(key);
      tx.oncomplete = () => resolve(true);
      tx.onerror = () => resolve(false);
      tx.onabort = () => resolve(false);
    } catch {
      resolve(false);
    }
  });
}

function idbAll(database) {
  return new Promise((resolve, reject) => {
    const tx = database.transaction(STORE, "readonly");
    const req = tx.objectStore(STORE).getAllKeys();
    const values = tx.objectStore(STORE).getAll();
    tx.oncomplete = () => {
      const keys = req.result || [];
      const rows = values.result || [];
      resolve(keys.map((key, i) => [String(key), rows[i]]));
    };
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}
