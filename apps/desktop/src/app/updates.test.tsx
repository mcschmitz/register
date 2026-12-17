import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { EngineProvider } from "../engine/context";
import { MockEngine } from "../engine/mock/MockEngine";
import { App } from "./App";
import { TasksProvider } from "./tasks";

function renderApp(engine: MockEngine, checksForUpdates: boolean) {
  window.location.hash = "#/r/reg-harbour-lane/settings";
  render(
    <EngineProvider
      engine={engine}
      app={{
        trial: false,
        version: "0.1.0",
        checksForUpdates,
        savesPrivateFiles: true,
        computerName: null,
      }}
    >
      <TasksProvider>
        <App />
      </TasksProvider>
    </EngineProvider>,
  );
  return userEvent.setup();
}

describe("Updates", () => {
  it("installs a newer version only after the person agrees", async () => {
    const engine = new MockEngine({ delayScale: 0, newerVersion: "0.2.0" });
    const install = vi.spyOn(engine, "installUpdate");
    const user = renderApp(engine, true);

    const banner = await screen.findByRole("status", { name: "Newer version" });
    expect(banner).toHaveTextContent("A newer version of Register (0.2.0) is ready to install.");
    await user.click(within(banner).getByRole("button", { name: "Install…" }));
    const dialog = await screen.findByRole("dialog", { name: "Install Register 0.2.0?" });
    expect(within(dialog).getByText(/You have version 0\.1\.0/)).toBeInTheDocument();
    expect(install).not.toHaveBeenCalled();

    await user.click(within(dialog).getByRole("button", { name: "Install and restart" }));
    expect(install).toHaveBeenCalledOnce();
  });

  it("never looks for newer versions in a copy built without updates, and says so", async () => {
    const engine = new MockEngine({ delayScale: 0, newerVersion: "0.2.0" });
    const check = vi.spyOn(engine, "checkForUpdate");
    renderApp(engine, false);

    expect(await screen.findByText(/doesn’t look for newer versions/)).toBeInTheDocument();
    expect(screen.queryByText(/A newer version of Register/)).not.toBeInTheDocument();
    expect(check).not.toHaveBeenCalled();
  });
});
