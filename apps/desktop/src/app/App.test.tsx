import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { EngineProvider } from "../engine/context";
import { MockEngine } from "../engine/mock";
import { statusText } from "../ui/ui";
import { App } from "./App";
import { TasksProvider } from "./tasks";

function renderApp(hash: string, engine = new MockEngine({ delayScale: 0 })) {
  window.location.hash = hash;
  render(
    <EngineProvider engine={engine}>
      <TasksProvider>
        <App />
      </TasksProvider>
    </EngineProvider>,
  );
  return { engine, user: userEvent.setup() };
}

const band = "#/r/reg-night-owls";

async function projectPane() {
  return within(await screen.findByRole("region", { name: "Project" }));
}

describe("App", () => {
  it("shows every project state in plain words", async () => {
    renderApp(band);
    const list = await screen.findByRole("main", { name: "Projects" });
    for (const status of [
      "up-to-date",
      "local-changes",
      "update-available",
      "local-changes-and-update",
      "not-downloaded",
    ] as const) {
      expect(within(list).getAllByText(statusText[status]).length).toBeGreaterThan(0);
    }
    expect(within(list).getByRole("link", { name: /Trash · 1/ })).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(
      /\b(commit|push|pull|merge|branch|checkout|bucket|credential|sync)/i,
    );
  });

  it("gets the latest version with the conflict choice the user made", async () => {
    const { engine, user } = renderApp(`${band}/p/prj-3`);
    const update = vi.spyOn(engine, "update");
    await user.click(await (await projectPane()).findByRole("button", { name: "Get latest" }));
    const dialog = await screen.findByRole("dialog", { name: "What changes in Glasshouse" });
    expect(await within(dialog).findByText("Strings print.wav")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Next: choose what to keep" }));
    await user.click(within(dialog).getByRole("radio", { name: /Keep mine/ }));
    await user.click(within(dialog).getByRole("button", { name: "Get version 5" }));
    expect(update).toHaveBeenCalledWith(
      "reg-night-owls",
      "prj-3",
      { "Glasshouse.als": "keep-mine" },
      expect.any(Function),
    );
    expect(await screen.findByText("Glasshouse now matches version 5.")).toBeInTheDocument();
  });

  it("offers the latest version when someone else shared first", async () => {
    const { user } = renderApp(`${band}/p/prj-2`);
    await user.click(await (await projectPane()).findByRole("button", { name: "Share changes" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(await within(dialog).findByLabelText("What did you change?"), "Harmony take 4");
    await user.click(within(dialog).getByRole("button", { name: "Share as version 4" }));
    expect(await within(dialog).findByText("Sam shared a version a moment ago.")).toBeVisible();
    await user.click(within(dialog).getByRole("button", { name: "Get latest" }));
    expect(
      await screen.findByRole("dialog", { name: "What changes in Paper Boats" }),
    ).toBeInTheDocument();
  });

  it("will not add a folder with files that would not share cleanly", async () => {
    const { user } = renderApp(band);
    await user.click(await screen.findByRole("button", { name: "Add project" }));
    const dialog = await screen.findByRole("dialog", { name: "Add a project" });
    await user.click(await within(dialog).findByRole("radio", { name: /Sketches for May/ }));
    expect(await within(dialog).findByText("4 files need your attention first.")).toBeVisible();
    expect(within(dialog).getByText("An app is still saving it.")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Share as version 1" })).toBeDisabled();
  });

  it("warns before freeing up space that holds unshared changes", async () => {
    const { user } = renderApp(`${band}/p/prj-4`);
    await user.click(await (await projectPane()).findByRole("button", { name: "Free up space" }));
    const dialog = await screen.findByRole("dialog", { name: "Free up space?" });
    expect(within(dialog).getByText(/3 changed files nobody else has yet/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Share changes first" })).toBeEnabled();
  });

  it("moves a project to the trash and puts it back", async () => {
    const { user } = renderApp(`${band}/p/prj-5`);
    await user.click(await (await projectPane()).findByRole("button", { name: "Move to trash" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Move to trash" }));
    await user.click(await screen.findByRole("link", { name: /Trash · 2/ }));
    const trash = await screen.findByRole("main", { name: "Trash" });
    await user.click(within(trash).getByRole("button", { name: "Put back: Northern Lights" }));
    const list = await screen.findByRole("main", { name: "Projects" });
    expect(await within(list).findByRole("link", { name: "Northern Lights" })).toBeInTheDocument();
  });
});
