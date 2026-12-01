import { useEffect } from "react";
import { Dashboard, DashList } from "./Dashboard";
import { Board, Card, Needs, Projects } from "./screens";
import { useHostUi } from "./host";
import { useRoute } from "./route";
import { startEvents, usePwa } from "./store";
import { ConnBanner, Toasts, UpdateBanner } from "./ui";
import { startUpdateWatch } from "./update";
import { TokenSetup } from "./Token";
import { startNotifications } from "./notify";
import { Settings } from "./Settings";
import { refreshHostAppearance } from "./theme";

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
      {route.page === "settings" && <Settings />}
      {route.page === "card" && <Card key={route.root + route.id} root={route.root} id={route.id} />}
      <Toasts />
    </div>
  );
}
