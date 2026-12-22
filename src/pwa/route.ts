import { useEffect, useState } from "react";

export type ListKind = "running" | "attention";

export type Route =
  | { page: "home" }
  | { page: "projects" }
  | { page: "needs"; root?: string }
  | { page: "list"; kind: ListKind }
  | { page: "settings" }
  | { page: "board"; root: string; col?: string }
  | { page: "queue"; root: string }
  | { page: "card"; root: string; id: string }
  | { page: "terms"; root: string }
  | { page: "term"; root: string; id: string };

export function parseRoute(hash: string): Route {
  const [path, query = ""] = hash.replace(/^#\/?/, "").split("?");
  const q = new URLSearchParams(query);
  const parts = path.split("/").filter(Boolean).map(decodeURIComponent);
  if (parts[0] === "settings") return { page: "settings" };
  if (parts[0] === "projects") return { page: "projects" };
  if (parts[0] === "needs") return { page: "needs", root: q.get("root") ?? undefined };
  if (parts[0] === "list" && (parts[1] === "running" || parts[1] === "attention"))
    return { page: "list", kind: parts[1] };
  if (parts[0] === "b" && parts[1]) return { page: "board", root: parts[1], col: q.get("col") ?? undefined };
  if (parts[0] === "q" && parts[1]) return { page: "queue", root: parts[1] };
  if (parts[0] === "t" && parts[1] && parts[2]) return { page: "card", root: parts[1], id: parts[2] };
  if (parts[0] === "term" && parts[1] && parts[2]) return { page: "term", root: parts[1], id: parts[2] };
  if (parts[0] === "term" && parts[1]) return { page: "terms", root: parts[1] };
  return { page: "home" };
}

export const hrefs = {
  /** the dashboard */
  home: "#/",
  projects: "#/projects",
  settings: "#/settings",
  /** every card that needs the user, or only those of one project */
  needs: (root?: string) => (root ? `#/needs?root=${encodeURIComponent(root)}` : "#/needs"),
  list: (kind: ListKind) => `#/list/${kind}`,
  queue: (root: string) => `#/q/${encodeURIComponent(root)}`,
  terms: (root: string) => `#/term/${encodeURIComponent(root)}`,
  term: (root: string, id: string) => `#/term/${encodeURIComponent(root)}/${encodeURIComponent(id)}`,
  board: (root: string, col?: string) =>
    `#/b/${encodeURIComponent(root)}${col ? `?col=${encodeURIComponent(col)}` : ""}`,
  card: (root: string, id: string) => `#/t/${encodeURIComponent(root)}/${encodeURIComponent(id)}`,
};

export function useRoute(): Route {
  const [r, setR] = useState(() => parseRoute(location.hash));
  useEffect(() => {
    const f = () => setR(parseRoute(location.hash));
    window.addEventListener("hashchange", f);
    return () => window.removeEventListener("hashchange", f);
  }, []);
  return r;
}
