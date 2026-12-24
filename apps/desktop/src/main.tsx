import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import "./i18n";
import { applyTheme } from "./lib/theme";
import App from "./App";
import { FloatApp } from "./components/FloatApp";
import { NotchApp } from "./components/NotchApp";

applyTheme();

// A file dropped where nothing takes it would replace the app with the file.
for (const type of ["dragover", "drop"] as const) {
  window.addEventListener(type, (e) => {
    if (e.defaultPrevented || !e.dataTransfer?.types.includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "none";
  });
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {window.__NOTCH__ ? <NotchApp /> : window.__FLOAT__ ? <FloatApp /> : <App />}
  </StrictMode>,
);
