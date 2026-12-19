// Bottom navigation of the phone app: the three places you go from anywhere, with how many agents
// wait for you.
import { Icon, type IconName } from "../components/icons";
import { needsYouCount } from "./board";
import { hrefs, type Route } from "./route";
import { usePwa } from "./store";

const TABS: { page: Route["page"]; href: string; label: string; icon: IconName }[] = [
  { page: "home", href: hrefs.home, label: "Home", icon: "cloud" },
  { page: "needs", href: hrefs.needs(), label: "Needs you", icon: "dot" },
  { page: "projects", href: hrefs.projects, label: "Projects", icon: "folder" },
];

export function TabBar({ page }: { page: Route["page"] }) {
  const boards = usePwa((s) => s.boards);
  const need = needsYouCount(Object.values(boards).flatMap((b) => b.tasks));
  return (
    <nav className="pwa-tabs" aria-label="Main">
      {TABS.map((t) => (
        <a
          key={t.page}
          href={t.href}
          className={page === t.page ? "on" : ""}
          aria-current={page === t.page ? "page" : undefined}
        >
          <Icon name={t.icon} size={20} />
          <span>{t.label}</span>
          {t.page === "needs" && need > 0 ? <b className="pwa-tabs-n">{need}</b> : null}
        </a>
      ))}
    </nav>
  );
}
