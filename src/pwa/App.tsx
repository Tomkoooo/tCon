import { useEffect } from "react";
import { Board, Card, Needs, Projects } from "./screens";
import { useHostUi } from "./host";
import { useRoute } from "./route";
import { startEvents, usePwa } from "./store";
import { ConnBanner, Toasts, UpdateBanner } from "./ui";
import { startUpdateWatch } from "./update";
import { TokenSetup } from "./Token";

export default function App() {
  const route = useRoute();
  const needToken = useHostUi((s) => s.needToken);
  useEffect(() => {
    if (needToken) return;
    startEvents();
    startUpdateWatch();
    void usePwa.getState().loadAll();
  }, [needToken]);

  if (needToken) return <TokenSetup />;
  return (
    <div className="shell">
      <ConnBanner />
      <UpdateBanner />
      {route.page === "projects" && <Projects />}
      {route.page === "needs" && <Needs />}
      {route.page === "board" && <Board key={route.root} root={route.root} />}
      {route.page === "card" && <Card key={route.root + route.id} root={route.root} id={route.id} />}
      <Toasts />
    </div>
  );
}
