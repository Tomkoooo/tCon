// Notifications on the phone / web app: in-page while it is open, Web Push when it is closed.
// Nothing asks for permission on load: `enableNotifications` runs from a button.
import { invoke, listen } from "../transport";
import { useHostUi } from "./host";
import {
  b64urlToBytes,
  defaultPrefs,
  kindOn,
  parsePayload,
  wanted,
  type NotifyPayload,
  type NotifyPrefs,
} from "./notifyLogic";

const KEY = "tcon.pwa.notify.v1";
const DEVICE_KEY = "tcon.pwa.device.v1";

export function loadPrefs(): NotifyPrefs {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) return { ...defaultPrefs(), ...(JSON.parse(raw) as Partial<NotifyPrefs>) };
  } catch {
    /* no storage */
  }
  return defaultPrefs();
}
let prefs = loadPrefs();
export const getPrefs = () => prefs;
export const kindOnFor = kindOn;

export function savePrefs(next: NotifyPrefs) {
  prefs = next;
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    /* private mode: kept for this page load */
  }
  void syncDevice();
}

export const notificationsSupported = () => typeof Notification !== "undefined";
export const pushSupported = () => notificationsSupported() && "serviceWorker" in navigator && "PushManager" in window;
export const permission = (): NotificationPermission => (notificationsSupported() ? Notification.permission : "denied");
/** iOS only delivers pushes to the installed home-screen app. */
export const needsInstall = () =>
  /iPhone|iPad|iPod/.test(navigator.userAgent) &&
  !(navigator as Navigator & { standalone?: boolean }).standalone &&
  !window.matchMedia("(display-mode: standalone)").matches;

const deviceLabel = () => {
  const ua = navigator.userAgent;
  const os = /iPhone/.test(ua)
    ? "iPhone"
    : /iPad/.test(ua)
      ? "iPad"
      : /Android/.test(ua)
        ? "Android"
        : /Mac/.test(ua)
          ? "Mac"
          : "Browser";
  return `${os} ${matchMedia("(display-mode: standalone)").matches ? "app" : "browser"}`;
};

const subscriptionBody = (sub: PushSubscription) => {
  const j = sub.toJSON();
  return {
    endpoint: j.endpoint,
    keys: j.keys,
    label: deviceLabel(),
    settings: { kinds: prefs.kinds, quiet: prefs.quiet },
  };
};

async function registration(): Promise<ServiceWorkerRegistration | null> {
  if (!("serviceWorker" in navigator)) return null;
  try {
    return (await navigator.serviceWorker.getRegistration()) ?? (await navigator.serviceWorker.ready);
  } catch {
    return null;
  }
}

/** Turn notifications on: asks for permission (call from a tap), then subscribes to Web Push when possible. */
export async function enableNotifications(): Promise<"push" | "page" | "denied"> {
  if (!notificationsSupported()) return "denied";
  const res = permission() === "granted" ? "granted" : await Notification.requestPermission();
  if (res !== "granted") return "denied";
  prefs = { ...prefs, enabled: true };
  savePrefs(prefs);
  if (!pushSupported()) return "page";
  try {
    const reg = await registration();
    if (!reg) return "page";
    const { key } = await invoke<{ key: string }>("push_public_key");
    const existing = await reg.pushManager.getSubscription();
    const sub =
      existing ??
      (await reg.pushManager.subscribe({
        userVisibleOnly: true,
        applicationServerKey: b64urlToBytes(key) as BufferSource,
      }));
    const { device } = await invoke<{ device: string }>("push_subscribe", subscriptionBody(sub));
    try {
      localStorage.setItem(DEVICE_KEY, device);
    } catch {
      /* ignore */
    }
    return "push";
  } catch {
    // no push (self-signed HTTPS, blocked service): the open app still notifies
    return "page";
  }
}

export async function disableNotifications(): Promise<void> {
  prefs = { ...prefs, enabled: false };
  savePrefs(prefs);
  try {
    const sub = await (await registration())?.pushManager.getSubscription();
    if (sub) {
      await invoke("push_unsubscribe", { endpoint: sub.endpoint }).catch(() => undefined);
      await sub.unsubscribe();
    }
    localStorage.removeItem(DEVICE_KEY);
  } catch {
    /* nothing subscribed */
  }
}

/** Keep the host's copy of this device's kinds and quiet hours in step (it filters pushes). */
async function syncDevice() {
  let device: string | null = null;
  try {
    device = localStorage.getItem(DEVICE_KEY);
  } catch {
    /* ignore */
  }
  if (!device || !prefs.enabled) return;
  await invoke("notify_settings_set", { device, kinds: prefs.kinds, quiet: prefs.quiet }).catch(() => undefined);
}

export const sendTest = () => invoke<{ pushed: number }>("notify_test");

/** Show a notification for an event from the stream, unless this device doesn't want it. */
async function onNotify(data: unknown) {
  const n = parsePayload(data);
  if (!n || !wanted(prefs, n.kind, Date.now()) || permission() !== "granted") return;
  if (!document.hidden) {
    // Looking at the app: a banner, not a system notification (a push for this event is skipped by the service worker).
    useHostUi.getState().toast(n.title + (n.body ? ` — ${n.body}` : ""), false);
    return;
  }
  await show(n);
}

async function show(n: NotifyPayload) {
  const reg = await registration();
  // The same `tag` as the push for this event: whichever comes second replaces the first.
  await reg?.showNotification(n.title, { body: n.body, tag: n.tag, data: { url: n.url }, icon: "/icon-192.png" });
}

let started = false;
export function startNotifications() {
  if (started) return;
  started = true;
  void listen<unknown>("notify", ({ payload }) => void onNotify(payload));
}
