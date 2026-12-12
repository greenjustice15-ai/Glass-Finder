import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./styles.css";
import { applyAppearance } from "./appearance";
import { useUi } from "./store";

// The theme before the settings arrive, and again when the system's changes.
applyAppearance({});
window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener("change", () => applyAppearance(useUi.getState().settings));

const root = document.getElementById("root");
if (!root) throw new Error("no #root element");
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
