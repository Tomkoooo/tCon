import { useEffect, useState } from "react";

export type Route =
  | { page: "projects" }
  | { page: "needs" }
  | { page: "settings" }
  | { page: "board"; root: string }
  | { page: "card"; root: string; id: string };

export function parseRoute(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  if (parts[0] === "needs") return { page: "needs" };
  if (parts[0] === "settings") return { page: "settings" };
  if (parts[0] === "b" && parts[1]) return { page: "board", root: parts[1] };
  if (parts[0] === "t" && parts[1] && parts[2]) return { page: "card", root: parts[1], id: parts[2] };
  return { page: "projects" };
}

export const hrefs = {
  projects: "#/",
  needs: "#/needs",
  settings: "#/settings",
  board: (root: string) => `#/b/${encodeURIComponent(root)}`,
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
