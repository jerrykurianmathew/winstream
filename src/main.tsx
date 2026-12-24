import { StrictMode, Suspense, lazy } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { ToastProvider } from "./store/ToastContext";
import "./styles/tokens.css";

const EmbeddedMpvHud = lazy(() =>
  import("./components/EmbeddedMpvHud").then((m) => ({
    default: m.EmbeddedMpvHud,
  }))
);

const isPlayerHudMode =
  new URLSearchParams(window.location.search).get("mode") === "player-hud";

if (isPlayerHudMode) {
  document.documentElement.classList.add("winstream-hud-mode");
  document.body.classList.remove("bg-[#09090b]");
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {isPlayerHudMode ? (
      <Suspense fallback={null}>
        <EmbeddedMpvHud />
      </Suspense>
    ) : (
      <ToastProvider>
        <App />
      </ToastProvider>
    )}
  </StrictMode>
);
