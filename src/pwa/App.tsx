import { lazy, Suspense, useEffect } from "react";
import { Dashboard, DashList } from "./Dashboard";
import { Board, Card, Needs, Projects } from "./screens";
import { Terminals } from "./Terminals";
import { Queue } from "./Queue";
import { useHostUi } from "./host";
import { useRoute } from "./route";
import { startEvents, usePwa } from "./store";
import { TabBar } from "./TabBar";
import { ConnBanner, Toasts, UpdateBanner } from "./ui";
import { startUpdateWatch } from "./update";
import { TokenSetup } from "./Token";
import { startNotifications } from "./notify";
import { Settings } from "./Settings";
import { refreshHostAppearance } from "./theme";

// xterm is big: load it only when a terminal opens.
const TerminalScreen = lazy(() => import("./Terminal"));

export default function App() {
  const route = useRoute();
  const needToken = useHostUi((s) => s.needToken);
  useEffect(() => {
    if (needToken) return;
    startEvents();
    startNotifications();
    startUpdateWatch();
    void usePwa.getState().loadAll();
    void refreshHostAppearance();
  }, [needToken]);

  if (needToken) return <TokenSetup />;
  return (
    <div className="shell">
      <ConnBanner />
      {route.page === "home" && <Dashboard />}
      <UpdateBanner />
      {route.page === "projects" && <Projects />}
      {route.page === "needs" && <Needs key={route.root ?? ""} root={route.root} />}
      {route.page === "list" && <DashList kind={route.kind} />}
      {route.page === "board" && <Board key={route.root + (route.col ?? "")} root={route.root} col={route.col} />}
      {route.page === "queue" && <Queue key={route.root} root={route.root} />}
      {route.page === "settings" && <Settings />}
      {route.page === "card" && <Card key={route.root + route.id} root={route.root} id={route.id} />}
      {route.page === "terms" && <Terminals key={route.root} root={route.root} />}
      {route.page === "term" && (
        <Suspense fallback={<p className="empty">Loading terminal…</p>}>
          <TerminalScreen key={route.root + route.id} root={route.root} id={route.id} />
        </Suspense>
      )}
      {["home", "needs", "projects", "list"].includes(route.page) && <TabBar page={route.page} />}
      <Toasts />
    </div>
  );
}
