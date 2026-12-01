import { lazy, Suspense, useEffect } from "react";
import { Board, Card, Needs, Projects } from "./screens";
import { Terminals } from "./Terminals";
import { useHostUi } from "./host";
import { useRoute } from "./route";
import { startEvents, usePwa } from "./store";
import { ConnBanner, Toasts } from "./ui";
import { TokenSetup } from "./Token";

// xterm is big: load it only when a terminal opens.
const TerminalScreen = lazy(() => import("./Terminal"));

export default function App() {
  const route = useRoute();
  const needToken = useHostUi((s) => s.needToken);
  useEffect(() => {
    if (needToken) return;
    startEvents();
    void usePwa.getState().loadAll();
  }, [needToken]);

  if (needToken) return <TokenSetup />;
  return (
    <div className="shell">
      <ConnBanner />
      {route.page === "projects" && <Projects />}
      {route.page === "needs" && <Needs />}
      {route.page === "board" && <Board key={route.root} root={route.root} />}
      {route.page === "card" && <Card key={route.root + route.id} root={route.root} id={route.id} />}
      {route.page === "terms" && <Terminals key={route.root} root={route.root} />}
      {route.page === "term" && (
        <Suspense fallback={<p className="empty">Loading terminal…</p>}>
          <TerminalScreen key={route.root + route.id} root={route.root} id={route.id} />
        </Suspense>
      )}
      <Toasts />
    </div>
  );
}
