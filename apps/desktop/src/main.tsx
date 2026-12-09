import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { TasksProvider } from "./app/tasks";
import { applyStoredTheme } from "./app/theme";
import { EngineProvider } from "./engine/context";
import { MockEngine } from "./engine/mock";
import "./styles.css";

const params = new URLSearchParams(window.location.search);
const engine = new MockEngine({
  scenario: params.get("scenario") === "empty" ? "empty" : "demo",
  delayScale: Number(params.get("speed") ?? 1),
});

applyStoredTheme();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <EngineProvider engine={engine}>
        <TasksProvider>
          <App />
        </TasksProvider>
      </EngineProvider>
    </StrictMode>,
  );
}
