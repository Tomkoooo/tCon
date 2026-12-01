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

// ---- Web Push (docs/phone.md "Notifications") ----
// The host sends {title, body, url, tag, kind}. If the app is open and visible it shows the event
// itself (a banner), so the push stays silent; otherwise the notification is shown here. The same
// `tag` means a second delivery of the same event replaces the first instead of adding one.
self.addEventListener("push", (e) => {
  let n = {};
  try {
    n = e.data ? e.data.json() : {};
  } catch {
    n = {};
  }
  const title = typeof n.title === "string" && n.title ? n.title : "tCon";
  const url = typeof n.url === "string" && n.url.startsWith("/#/") ? n.url : "/#/";
  e.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((list) => {
      if (list.some((c) => c.visibilityState === "visible")) return undefined;
      return self.registration.showNotification(title, {
        body: typeof n.body === "string" ? n.body : "",
        tag: typeof n.tag === "string" ? n.tag : undefined,
        icon: "/icon-192.png",
        badge: "/icon-192.png",
        data: { url },
      });
    }),
  );
});

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const url = (e.notification.data && e.notification.data.url) || "/#/";
  e.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then(async (list) => {
      const open = list.find((c) => new URL(c.url).origin === self.location.origin);
      if (open) {
        // Same page, new hash: no reload, the app's router follows the hash.
        await open.focus().catch(() => undefined);
        if ("navigate" in open) return open.navigate(url).catch(() => self.clients.openWindow(url));
        return undefined;
      }
      return self.clients.openWindow(url);
    }),
  );
});
