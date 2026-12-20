import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { EmbeddedMpvHud } from "./components/EmbeddedMpvHud";
import "./styles/tokens.css";

const isPlayerHudMode =
  new URLSearchParams(window.location.search).get("mode") === "player-hud";

if (isPlayerHudMode) {
  document.documentElement.classList.add("winstream-hud-mode");
  document.body.classList.remove("bg-[#09090b]");
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>{isPlayerHudMode ? <EmbeddedMpvHud /> : <App />}</StrictMode>
);
