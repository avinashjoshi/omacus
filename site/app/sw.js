// Service worker for the Omacus web app. After the first visit the shell is cached,
// so a reload — including one that bypasses the HTTP cache — still opens offline.
// A new version waits in its own cache. The page saves the open edit, then asks
// this worker to take over.
//
// Taking over deletes older omacus-app caches only. Pages stay in the browser's
// own store. This file never opens that store.

const APP_VERSION = "1.0.24";
const RELEASE_HIGHLIGHTS = [];
const CACHE = `omacus-app-${APP_VERSION}`;

const APP_FILES = [
  "./",
  "index.html",
  "app.js",
  "version.js",
  "tree.js",
  "layer.js",
  "seed.js",
  "examples.js",
  "app.css",
  "editor.js",
  "worker.js",
  "store.js",
  "trust.js",
  "frame.js",
  "recover.js",
  "backup.js",
  "sync.js",
  "recovery-words.js",
  "word-check.js",
  "sync-config.js",
  "sync-link.mjs",
  "device-name.js",
  "sync-save.mjs",
  "library-state.mjs",
  "sync-vaults.mjs",
  "sync-leader.mjs",
  "migrate.js",
  "migrate-client.js",
  "migrate-protocol.js",
  "migrate.html",
  "manifest.webmanifest",
  "pkg/omacus_web.js",
  "pkg/omacus_web_bg.wasm",
  "pkg/omacus_sync_web.js",
  "pkg/omacus_sync_web_bg.wasm",
];

const SHARED = [
  "/css/site.css",
  "/css/tokens.css",
  "/fonts/jetbrains-mono-latin.woff2",
  "/fonts/inter-latin.woff2",
  "/fonts/inter-tight-latin.woff2",
  "/img/icon.svg",
  "/img/icon-192.png",
  "/img/icon-512.png",
  "/img/apple-touch-icon.png",
];

function shellUrls() {
  const files = new Set([...APP_FILES, "manifest.webmanifest", ...SHARED]);
  return [...files].map((path) => new URL(path, self.location).href);
}

self.addEventListener("install", (e) => {
  e.waitUntil((async () => {
    try {
      await storeShell();
    } catch (error) {
      await caches.delete(CACHE);
      throw error;
    }
  })());
});

self.addEventListener("activate", (e) => {
  e.waitUntil((async () => {
    const keys = await caches.keys();
    await Promise.all(
      keys
        .filter((key) => key.startsWith("omacus-app-") && key !== CACHE)
        .map((key) => caches.delete(key)),
    );
    await self.clients.claim();
  })());
});

function isScript(req) {
  const path = new URL(req.url).pathname;
  return path.endsWith(".js") || path.endsWith(".mjs") || path.endsWith(".wasm");
}

function isDocument(req) {
  if (req.mode === "navigate") return true;
  const path = new URL(req.url).pathname;
  return path.endsWith(".html") || path.endsWith(".htm") || path.endsWith("/");
}

// A missing file on the host comes back as the app page. That page is not a
// script, a word list, or any other file. Caching it would leave the next
// launch stuck, or show the page's markup where a word should be.
function honest(res, req) {
  if (!res || !res.ok) return false;
  const html = (res.headers.get("content-type") || "").includes("text/html");
  if (html && !isDocument(req)) return false;
  if (isScript(req)) return !html;
  return true;
}

// One cache operation at a time. A write that is still reading a socket holds
// WebKit's cache lock, and the next match never answers, so a reload stays on
// the loading line.
let cacheQueue = Promise.resolve();

function enqueue(task) {
  const run = cacheQueue.then(task, task);
  cacheQueue = run.then(() => {}, () => {});
  return run;
}

// Read the whole body before anything is stored. A socket the server dropped
// must not be the body of a cache write. cache: "reload" skips the HTTP cache
// so this install cannot store a copy the browser already kept.
function fetchFresh(url, ms) {
  const ctrl = new AbortController();
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => {
      ctrl.abort();
      reject(new Error("timed out"));
    }, ms);
  });
  const done = (async () => {
    const res = await fetch(url, { signal: ctrl.signal, cache: "reload" });
    const body = await res.arrayBuffer();
    // fetch already decoded the bytes. Keeping the encoded length or encoding
    // would make the stored body unread, and the next launch would sit on the
    // loading line.
    const skip = new Set(["content-encoding", "content-length", "transfer-encoding", "connection", "keep-alive"]);
    const headers = new Headers();
    res.headers.forEach((value, name) => {
      if (skip.has(name)) return;
      try { headers.set(name, value); } catch { /* A hop-by-hop header cannot be stored. */ }
    });
    return new Response(body, { status: res.status, statusText: res.statusText, headers });
  })();
  done.catch(() => {});
  return Promise.race([done, timeout]).finally(() => clearTimeout(timer));
}

// Every shell file is fetched before any of it is stored. A short set is thrown
// away, so a waiting worker never serves a mix of two versions.
async function storeShell() {
  const urls = shellUrls();
  const entry = APP_FILES.find((path) => /(^|\/)app\.js(\?|$)/.test(path));
  const fresh = await Promise.all(urls.map(async (url) => {
    const res = await fetchFresh(url, 20000);
    if (!honest(res, new Request(url))) throw new Error(url);
    if (isAppNavigation(new URL(url).pathname)) {
      const html = await res.clone().text();
      if (!html.includes(`src="${entry}"`)) throw new Error(url);
    }
    return [url, res];
  }));
  const cache = await caches.open(CACHE);
  for (const [url, res] of fresh) await enqueue(() => cache.put(url, res));
  const stored = new Set((await enqueue(() => cache.keys())).map((req) => req.url));
  for (const url of urls) {
    if (!stored.has(url)) throw new Error(url);
  }
}

function offline() {
  return new Response("Offline", {
    status: 503,
    headers: { "content-type": "text/plain; charset=utf-8" },
  });
}

function isAppNavigation(pathname) {
  const base = new URL("./", self.location);
  const root = base.pathname;
  const bare = root.length > 1 ? root.replace(/\/$/, "") : root;
  const index = new URL("index.html", base).pathname;
  return pathname === root || pathname === bare || pathname === index;
}

function isVersionProbe(pathname) {
  return pathname.endsWith("/version.json");
}

self.addEventListener("fetch", (e) => {
  const req = e.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname === "/v1" || url.pathname.startsWith("/v1/")) return;
  // The open page compares this with the copy it is running. A cached answer
  // would hide the new version.
  if (isVersionProbe(url.pathname)) {
    e.respondWith(fetch(req, { cache: "no-store" }).catch(() => offline()));
    return;
  }
  if (req.mode === "navigate") {
    if (isAppNavigation(url.pathname)) e.respondWith(installedPage());
    return;
  }
  e.respondWith((async () => {
    const cache = await caches.open(CACHE);
    const hit = await enqueue(() => cache.match(req));
    if (hit && honest(hit, req)) return hit;
    try {
      const res = await fetchFresh(req, 15000);
      if (honest(res, req)) {
        if (!isDocument(req)) await enqueue(() => cache.put(req, res.clone()));
        return res;
      }
    } catch {
      // Offline. The shell is whatever this version stored.
    }
    return offline();
  })());
});

async function installedPage() {
  const key = new URL("./", self.location).href;
  const cache = await caches.open(CACHE);
  const cached = (await enqueue(() => cache.match(key)))
    || (await enqueue(() => cache.match(new URL("index.html", self.location).href)));
  return cached || fetchFresh(key, 15000).catch(() => offline());
}

self.addEventListener("message", (e) => {
  if (e.data?.type === "update-info") {
    e.ports[0]?.postMessage({ version: APP_VERSION, highlights: RELEASE_HIGHLIGHTS });
    return;
  }
  if (e.data?.type === "skip-waiting") {
    e.waitUntil(self.skipWaiting());
    return;
  }
  if (e.data?.type === "shell-status") {
    const source = e.source;
    const port = e.ports[0];
    e.waitUntil(
      (async () => {
        const cache = await caches.open(CACHE);
        const keys = new Set((await enqueue(() => cache.keys())).map((req) => req.url));
        const missing = shellUrls().filter((url) => !keys.has(url));
        const reply = { type: "shell-status", ready: missing.length === 0, missing };
        if (port) port.postMessage(reply);
        else source?.postMessage(reply);
      })(),
    );
  }
});
