// Service worker of the tCon phone app. It caches the app shell only (the page, /assets/*, the
// manifest and icons). It never touches /api/* (board data, event stream) or /term/* (terminal).
// `__TCON_VERSION__` is replaced by the build (vite.config.ts), so every release has its own cache and
// the activate step below drops the old one.
const CACHE = "tcon-shell-__TCON_VERSION__";
const OFFLINE = `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>tCon</title><body style="font:16px system-ui;background:#0d0452;color:#e8e6f8;display:grid;place-items:center;min-height:100vh;margin:0;text-align:center">
<main><h1>Host unreachable</h1><p>Check Tailscale, then reload.</p></main>`;

const isShell = (url) =>
  url.origin === self.location.origin &&
  !url.pathname.startsWith("/api/") &&
  !url.pathname.startsWith("/term/") &&
  (url.pathname === "/" || url.pathname.startsWith("/assets/") || /\.(png|webmanifest|svg|ico)$/.test(url.pathname));

self.addEventListener("install", (e) => {
  e.waitUntil(
    caches
      .open(CACHE)
      .then((c) => c.addAll(["/", "/manifest.webmanifest", "/icon-192.png"]))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (e) => {
  const req = e.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin || url.pathname.startsWith("/api/") || url.pathname.startsWith("/term/"))
    return;

  if (req.mode === "navigate") {
    // network first so a new deploy shows up; the cached shell (or the offline note) when unreachable
    e.respondWith(
      fetch(req)
        .then((res) => {
          if (res.ok) caches.open(CACHE).then((c) => c.put("/", res.clone()));
          return res;
        })
        .catch(() =>
          caches
            .match("/")
            .then(
              (hit) =>
                hit || new Response(OFFLINE, { status: 503, headers: { "Content-Type": "text/html; charset=utf-8" } }),
            ),
        ),
    );
    return;
  }
  if (!isShell(url)) return;
  // hashed assets never change: cache first
  e.respondWith(
    caches.match(req).then(
      (hit) =>
        hit ||
        fetch(req).then((res) => {
          if (res.ok) caches.open(CACHE).then((c) => c.put(req, res.clone()));
          return res;
        }),
    ),
  );
});
