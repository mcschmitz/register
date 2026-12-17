import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { TasksProvider } from "./app/tasks";
import { EngineProvider } from "./engine/context";
import type { Engine } from "./engine/types";
import "./styles.css";

/** The real engine inside the desktop app; the mock in a plain browser, for development. */
async function chooseEngine(): Promise<Engine> {
  if ("__TAURI_INTERNALS__" in window) {
    const { TauriEngine } = await import("./engine/tauri");
    return new TauriEngine();
  }
  const { MockEngine } = await import("./engine/mock/MockEngine");
  const params = new URLSearchParams(window.location.search);
  return new MockEngine({
    scenario: params.get("scenario") === "empty" ? "empty" : "demo",
    delayScale: Number(params.get("speed") ?? 1),
    trial: params.has("trial"),
    newerVersion: params.get("newer") ?? undefined,
    simulateOthers: params.has("others"),
    missingFolder: params.has("missing"),
    returnedFolder: params.has("returned"),
    amazon: params.has("amazon"),
  });
}

const root = document.getElementById("root");
if (root) {
  void chooseEngine().then(async (engine) => {
    const app = await engine.appInfo();
    createRoot(root).render(
      <StrictMode>
        <EngineProvider engine={engine} app={app}>
          <TasksProvider>
            <App />
          </TasksProvider>
        </EngineProvider>
      </StrictMode>,
    );
  });
}
