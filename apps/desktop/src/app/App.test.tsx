import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { EngineProvider } from "../engine/context";
import { MockEngine } from "../engine/mock/MockEngine";
import type { FolderComparison } from "../engine/projectTypes";
import { type AppInfo, EngineError } from "../engine/types";
import { App } from "./App";
import { TasksProvider } from "./tasks";

function renderApp(hash: string, engine = new MockEngine({ delayScale: 0 }), app?: AppInfo) {
  window.location.hash = hash;
  render(
    <EngineProvider engine={engine} app={app}>
      <TasksProvider>
        <App />
      </TasksProvider>
    </EngineProvider>,
  );
  return { engine, user: userEvent.setup() };
}

const studio = "#/r/reg-harbour-lane";
const previewGoogleCode = "register-setup1-" + "x".repeat(20);

function delayReply() {
  let release!: () => void;
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  return {
    pending,
    release: () =>
      act(() => {
        release();
        return pending;
      }),
  };
}

async function setupStep(user: ReturnType<typeof userEvent.setup>, provider: string) {
  await user.click(await screen.findByRole("button", { name: "Start" }));
  expect(screen.getByRole("button", { name: "Next" })).toBeDisabled();
  await user.click(screen.getByRole("button", { name: `Open ${provider}` }));
  await user.click(await screen.findByRole("button", { name: "Next" }));
  await user.click(screen.getByRole("button", { name: "I have the code" }));
}

async function backToProviders(user: ReturnType<typeof userEvent.setup>) {
  for (let step = 0; step < 3; step++) {
    await user.click(screen.getByRole("button", { name: "Back" }));
  }
}

async function joinSpringCatalogue(user: ReturnType<typeof userEvent.setup>) {
  await user.type(await screen.findByLabelText("Invite code"), "register1-abcdefghijklmnop");
  await user.click(screen.getByRole("button", { name: "Check the code" }));
  await user.click(await screen.findByRole("button", { name: "Choose folder…" }));
  await user.click(await screen.findByRole("button", { name: "Join Spring Catalogue" }));
  await screen.findByRole("heading", { name: "Spring Catalogue" });
}

async function projectPane() {
  return within(await screen.findByRole("region", { name: "Project" }));
}

describe("App", () => {
  it("shows each project’s status alongside its name", async () => {
    renderApp(studio);
    const list = await screen.findByRole("main", { name: "Projects" });
    for (const [project, status] of [
      ["Northern Lights", "Up to date"],
      ["Velvet Hour", "Your changes"],
      ["Midnight Drive", "New version"],
      ["Glasshouse Rebrand", "New version + your changes"],
      ["Festival Posters", "Not downloaded"],
    ] as const) {
      expect(within(list).getByRole("link", { name: project }).closest("li")).toHaveTextContent(
        status,
      );
    }
    expect(within(list).getByRole("link", { name: /Trash · 1/ })).toBeInTheDocument();
    expect(within(list).getByText("A project this app can’t read")).toBeInTheDocument();
  });

  it("filters by part of a name even when a project folder is unavailable", async () => {
    const engine = new MockEngine({ delayScale: 0 });
    const original = engine.listProjects.bind(engine);
    vi.spyOn(engine, "listProjects").mockImplementation(async (register) => {
      const list = await original(register);
      return {
        ...list,
        projects: list.projects.map((p) =>
          p.name === "Velvet Hour" ? { ...p, status: "folder-unavailable", link: "Samples" } : p,
        ),
      };
    });
    const { user } = renderApp(studio, engine);
    const list = within(await screen.findByRole("main", { name: "Projects" }));
    expect(await list.findByRole("link", { name: "Velvet Hour" })).toBeInTheDocument();
    const search = list.getByRole("searchbox", { name: "Find a project" });
    await user.type(search, "hour");
    expect(list.getByRole("link", { name: "Velvet Hour" }).closest("li")).toHaveTextContent(
      "Folder unavailable",
    );
    expect(list.queryByRole("link", { name: "Northern Lights" })).not.toBeInTheDocument();
    await user.type(search, "zzz");
    expect(list.getByText(/No project matches/)).toBeInTheDocument();
  });

  it("shows unshared edits on a project that was moved to the trash", async () => {
    const { user } = renderApp(`${studio}/p/prj-4`);
    await user.click(await (await projectPane()).findByRole("button", { name: "Move to trash" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Move to trash" }));
    await user.click(await screen.findByRole("link", { name: /Trash · 2/ }));
    const trash = await screen.findByRole("main", { name: "Trash" });
    await user.click(within(trash).getByRole("link", { name: "Velvet Hour" }));
    const panel = within(await screen.findByRole("region", { name: "Project" }));
    expect(await panel.findByText(/\+ your changes/)).toBeInTheDocument();
  });

  it("keeps actions out of the list and offers one main action in the panel", async () => {
    const { user } = renderApp(`${studio}/p/prj-3`);
    const list = within(await screen.findByRole("main", { name: "Projects" }));
    expect(list.queryAllByRole("button")).toHaveLength(0);
    const before = await projectPane();
    expect(await before.findByRole("button", { name: "Get latest" })).toBeInTheDocument();
    expect(before.queryByRole("button", { name: "Share changes" })).not.toBeInTheDocument();
    await user.click(list.getByRole("link", { name: "Northern Lights" }));
    const panel = within(await screen.findByRole("region", { name: "Project" }));
    expect(await panel.findByRole("heading", { name: "Northern Lights" })).toBeInTheDocument();
    for (const name of ["Get latest", "Share changes", "Download"]) {
      expect(panel.queryByRole("button", { name })).not.toBeInTheDocument();
    }
  });

  it("puts the shared version next to what is on this computer", async () => {
    const { user } = renderApp(`${studio}/p/prj-3`);
    const list = within(await screen.findByRole("main", { name: "Projects" }));
    const facts = (project: string) =>
      waitFor(() => {
        const panel = within(screen.getByRole("region", { name: "Project" }));
        expect(panel.getByRole("heading", { name: project })).toBeInTheDocument();
        return [
          panel.getByText("Shared version", { selector: "dt" }),
          panel.getByText("On this computer", { selector: "dt" }),
        ].map((label) => label.nextElementSibling?.firstElementChild?.textContent);
      });
    expect(await facts("Glasshouse Rebrand")).toEqual(["Version 5", "Version 4 + your changes"]);
    await user.click(list.getByRole("link", { name: "Northern Lights" }));
    expect(await facts("Northern Lights")).toEqual(["Version 8", "Version 8"]);
    await user.click(list.getByRole("link", { name: "Festival Posters" }));
    expect((await facts("Festival Posters"))[1]).toBe("Not downloaded");
  });

  it("gets the latest version with the conflict choice the user made", async () => {
    const { engine, user } = renderApp(`${studio}/p/prj-3`);
    const update = vi.spyOn(engine, "update");
    await user.click(await (await projectPane()).findByRole("button", { name: "Get latest" }));
    const dialog = await screen.findByRole("dialog", {
      name: "What changes in Glasshouse Rebrand",
    });
    expect(await within(dialog).findByText("Brand guide print.pdf")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Next: choose what to keep" }));
    expect(within(dialog).getByRole("radio", { name: /Keep both.*conflict, Mia,/ })).toBeChecked();
    await user.click(within(dialog).getByRole("radio", { name: /Keep mine/ }));
    await user.click(within(dialog).getByRole("button", { name: "Get version 5" }));
    expect(update).toHaveBeenCalledWith(
      "reg-harbour-lane",
      "prj-3",
      5,
      { "Brand guide.indd": "keep-mine" },
      expect.any(Function),
    );
    expect(
      await screen.findByText("Glasshouse Rebrand now matches version 5."),
    ).toBeInTheDocument();
  });

  it("closes the share dialog at once and offers the latest version when someone shared first", async () => {
    const { user } = renderApp(`${studio}/p/prj-2`);
    await user.click(await (await projectPane()).findByRole("button", { name: "Share changes" }));
    const dialog = await screen.findByRole("dialog");
    await user.type(
      await within(dialog).findByLabelText("What did you change?"),
      "Harbour at dawn",
    );
    await user.click(within(dialog).getByRole("button", { name: "Share as version 4" }));
    expect(dialog).not.toBeInTheDocument();
    const panel = await projectPane();
    expect(
      await panel.findByText("Someone shared a newer version first. Get it, then try again."),
    ).toBeVisible();
    expect(panel.queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
    await user.click(await panel.findByRole("button", { name: "Get latest" }));
    expect(
      await screen.findByRole("dialog", { name: "What changes in Ferry Documentary" }),
    ).toBeInTheDocument();
  });

  it("shows what to check in each chosen folder before sharing without blocking it", async () => {
    const { user } = renderApp(studio);
    await user.click(await screen.findByRole("button", { name: "Add project" }));
    const dialog = await screen.findByRole("dialog", { name: "Add projects" });
    await user.click(await within(dialog).findByRole("checkbox", { name: /Untitled Idea 12/ }));
    expect(
      await within(dialog).findByText(/“Hum 2.wav” in Untitled Idea 12.als is missing/),
    ).toBeVisible();
    expect(within(dialog).getByText(/Saved with Live 12.1.5/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Share 1 project" })).toBeEnabled();
  });

  it("leaves out a chosen folder whose files would not share cleanly", async () => {
    const { engine, user } = renderApp(studio);
    const startAdd = vi.spyOn(engine, "startAdd");
    await user.click(await screen.findByRole("button", { name: "Add project" }));
    const dialog = await screen.findByRole("dialog", { name: "Add projects" });
    await user.click(await within(dialog).findByRole("checkbox", { name: /Moodboard for May/ }));
    await user.click(within(dialog).getByRole("checkbox", { name: /Choir Takes/ }));
    expect(await within(dialog).findByText("4 files need your attention first.")).toBeVisible();
    expect(within(dialog).getByText("An app is still saving it.")).toBeInTheDocument();
    await user.click(await within(dialog).findByRole("button", { name: "Share 1 project" }));
    expect(startAdd.mock.calls).toEqual([["reg-harbour-lane", "Choir Takes", "First version"]]);
  });

  it("lists every chosen folder at once and shares them in the background", async () => {
    const { engine, user } = renderApp(studio);
    const asked: string[] = [];
    vi.spyOn(engine, "continueAdd").mockImplementation((_, project, onProgress) => {
      asked.push(project);
      const first = asked.length === 1;
      onProgress({
        phase: first ? "uploading" : "waiting",
        doneBytes: first ? 300_000_000 : 0,
        totalBytes: first ? 901_000_000 : 0,
        doneFiles: first ? 40 : 0,
        totalFiles: first ? 142 : 0,
      });
      return new Promise(() => {});
    });
    await user.click(await screen.findByRole("button", { name: "Add project" }));
    const dialog = await screen.findByRole("dialog", { name: "Add projects" });
    await user.click(await within(dialog).findByRole("checkbox", { name: /Late Night Loops/ }));
    await user.click(within(dialog).getByRole("checkbox", { name: /Choir Takes/ }));
    await user.click(await within(dialog).findByRole("button", { name: "Share 2 projects" }));

    await waitFor(() => {
      expect(dialog).not.toBeInTheDocument();
    });
    const list = within(await screen.findByRole("main", { name: "Projects" }));
    const row = async (name: string) => (await list.findByRole("link", { name })).closest("li");
    expect(await row("Choir Takes")).toHaveTextContent("Waiting its turn");
    expect(await row("Late Night Loops")).toHaveTextContent("Sharing for the first time");
    const panel = await projectPane();
    expect(panel.getByRole("heading", { name: "Late Night Loops" })).toBeInTheDocument();
    expect(panel.getByText("601 MB to go")).toBeInTheDocument();
    expect(panel.getByRole("button", { name: "Cancel sharing" })).toBeEnabled();
  });

  it("continues an add that stopped before it was done", async () => {
    const { user } = renderApp(`${studio}/p/prj-coastline`);
    const panel = await projectPane();
    expect(await panel.findByText("Not finished")).toBeInTheDocument();
    await user.click(panel.getByRole("button", { name: "Continue sharing" }));
    expect(
      await screen.findByText("Coastline Sketches is shared with Harbour Lane Studio."),
    ).toBeInTheDocument();
    const list = within(await screen.findByRole("main", { name: "Projects" }));
    const row = (await list.findByRole("link", { name: "Coastline Sketches" })).closest("li");
    await waitFor(() => {
      expect(row).toHaveTextContent("Up to date");
    });
  });

  it("cancels an add from its panel and offers the folder again", async () => {
    const { user } = renderApp(`${studio}/p/prj-coastline`);
    await user.click(await (await projectPane()).findByRole("button", { name: "Cancel sharing" }));
    const confirm = await screen.findByRole("dialog", { name: "Stop sharing Coastline Sketches?" });
    await user.click(within(confirm).getByRole("button", { name: "Stop sharing" }));
    expect(
      await screen.findByText("Stopped sharing Coastline Sketches. Its folder is as it was."),
    ).toBeInTheDocument();
    const list = within(await screen.findByRole("main", { name: "Projects" }));
    await waitFor(() => {
      expect(list.queryByRole("link", { name: "Coastline Sketches" })).not.toBeInTheDocument();
    });
    await user.click(screen.getByRole("button", { name: "Add project" }));
    const dialog = await screen.findByRole("dialog", { name: "Add projects" });
    expect(
      await within(dialog).findByRole("checkbox", { name: /Coastline Sketches/ }),
    ).toBeInTheDocument();
  });

  it("shows a failed add on its panel and tries again from there", async () => {
    const { user } = renderApp(studio);
    await user.click(await screen.findByRole("button", { name: "Add project" }));
    const dialog = await screen.findByRole("dialog", { name: "Add projects" });
    await user.click(
      await within(dialog).findByRole("checkbox", { name: /Harbour Field Recordings/ }),
    );
    await user.click(await within(dialog).findByRole("button", { name: "Share 1 project" }));
    const panel = await projectPane();
    expect(await panel.findByText("Couldn’t share it")).toBeInTheDocument();
    expect(panel.getByText(/can’t reach the online storage/)).toBeInTheDocument();
    await user.click(panel.getByRole("button", { name: "Try again" }));
    expect(
      await screen.findByText("Harbour Field Recordings is shared with Harbour Lane Studio."),
    ).toBeInTheDocument();
  });

  it("asks before freeing up space that holds unshared changes", async () => {
    const { engine, user } = renderApp(`${studio}/p/prj-4`);
    const freeUpSpace = vi.spyOn(engine, "freeUpSpace");
    await user.click(await (await projectPane()).findByRole("button", { name: "Free up space" }));
    const dialog = await screen.findByRole("dialog", { name: "Free up space?" });
    expect(within(dialog).getByText(/3 changed files nobody else has yet/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Share changes first" })).toBeEnabled();
    await user.click(
      within(dialog).getByRole("button", { name: "Put changes aside and free up space" }),
    );
    expect(freeUpSpace).toHaveBeenCalledWith("reg-harbour-lane", "prj-4", true);
  });

  it("moves a project to the trash and puts it back", async () => {
    const { user } = renderApp(`${studio}/p/prj-5`);
    await user.click(await (await projectPane()).findByRole("button", { name: "Move to trash" }));
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Move to trash" }));
    await user.click(await screen.findByRole("link", { name: /Trash · 2/ }));
    const trash = await screen.findByRole("main", { name: "Trash" });
    await user.click(within(trash).getByRole("link", { name: "Northern Lights" }));
    await user.click(await (await projectPane()).findByRole("button", { name: "Put back" }));
    const putBack = await screen.findByRole("dialog", { name: "Put Northern Lights back?" });
    await user.click(within(putBack).getByRole("button", { name: "Put back" }));
    const list = await screen.findByRole("main", { name: "Projects" });
    expect(await within(list).findByRole("link", { name: "Northern Lights" })).toBeInTheDocument();
  });

  it("shows where each register’s files are kept in the list and on its own screen", async () => {
    const { user } = renderApp("#/");
    const studioLink = await screen.findByRole("link", { name: "Harbour Lane Studio" });
    const filmLink = await screen.findByRole("link", { name: "Lena’s Short Film" });
    expect(studioLink.closest("li")).toHaveTextContent("Google Cloud · register-harbour-lane-k3x9");
    expect(filmLink.closest("li")).toHaveTextContent("Amazon Web Services · lena-short-film");

    await user.click(studioLink);
    expect(await screen.findByRole("banner")).toHaveTextContent(
      "Google Cloud · register-harbour-lane-k3x9",
    );
  });

  it("shows where an invite leads and asks before joining", async () => {
    const { engine, user } = renderApp("#/join");
    const check = vi.spyOn(engine, "checkInvite");
    const join = vi.spyOn(engine, "joinRegister");
    const code = "register1-abcdefghijklmnopqrstuvwxyz234567";
    await user.type(await screen.findByLabelText("Invite code"), code);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    const details = await screen.findByRole("region", { name: "Where this code leads" });
    expect(check).toHaveBeenCalledOnce();
    expect(details).toHaveTextContent("This code lets you join Spring Catalogue as Mia.");
    expect(details).toHaveTextContent("Google Cloud");
    expect(screen.queryByLabelText("Invite code")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Choose folder…" }));
    await user.click(await screen.findByRole("button", { name: "Join Spring Catalogue" }));
    expect(await screen.findByRole("heading", { name: "Spring Catalogue" })).toBeInTheDocument();
    expect(join).toHaveBeenCalledWith(check.mock.calls[0]?.[0], "/Users/mia/Projects/Register");
  });

  it("discards an invite check whose id arrives after Back", async () => {
    const { engine, user } = renderApp("#/join");
    const response = delayReply();
    vi.spyOn(engine, "beginInviteCheck").mockImplementation(async () => {
      await response.pending;
      return 71;
    });
    const check = vi.spyOn(engine, "checkInvite");
    const forget = vi.spyOn(engine, "forgetInvite");
    await user.type(await screen.findByLabelText("Invite code"), "example");
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await user.click(screen.getByRole("link", { name: "Back" }));
    await screen.findByRole("link", { name: "Harbour Lane Studio" });
    await response.release();

    expect(forget).toHaveBeenCalledWith(71);
    expect(check).not.toHaveBeenCalled();
  });

  it("compares a folder that is already there and uses it with the choices made", async () => {
    const { engine, user } = renderApp("#/join");
    const useFolder = vi.spyOn(engine, "useFolder");
    await joinSpringCatalogue(user);
    await user.click(await screen.findByRole("link", { name: "Tour Jingle" }));
    const pane = await projectPane();
    expect(await pane.findByText(/already a folder called “Tour Jingle”/)).toBeInTheDocument();
    expect(pane.queryByRole("button", { name: "Download" })).not.toBeInTheDocument();

    await user.click(pane.getByRole("button", { name: "Compare with the shared version" }));
    const dialog = await screen.findByRole("dialog", { name: "Your folder and version 2" });
    expect(dialog).toHaveTextContent("Only in the shared version1 fileAdded");
    expect(dialog).toHaveTextContent("Only in your folder1 fileStay as they are");
    expect(dialog).toHaveTextContent("Live Sets change every time they’re saved");
    await user.click(within(dialog).getByRole("button", { name: "Next: choose what to keep" }));
    await user.click(within(dialog).getByRole("radio", { name: /Keep mine/ }));
    await user.click(within(dialog).getByRole("button", { name: "Use this folder" }));

    expect(useFolder).toHaveBeenCalledWith(
      "reg-tour",
      expect.any(String),
      2,
      expect.any(String),
      { "Tour Jingle.als": "keep-mine" },
      null,
      null,
      expect.any(Function),
    );
    expect(await pane.findByText("Your changes", { selector: "h3" })).toBeInTheDocument();
    expect(pane.getByText("Hum take 3.wav")).toBeInTheDocument();
  });

  it("compares a folder that came back with the version this computer had and asks about missing files", async () => {
    const engine = new MockEngine({ delayScale: 0, returnedFolder: true });
    const { user } = renderApp(studio, engine);
    const useFolder = vi.spyOn(engine, "useFolder");
    const list = await screen.findByRole("main", { name: "Projects" });
    await user.click(await within(list).findByRole("link", { name: /Northern Lights/ }));
    const pane = await projectPane();
    expect(await pane.findByText(/isn’t what this computer had/)).toBeInTheDocument();
    expect(pane.queryByRole("button", { name: /Free up space/ })).not.toBeInTheDocument();
    expect(pane.queryByText("Your changes", { selector: "h3" })).not.toBeInTheDocument();

    await user.click(pane.getByRole("button", { name: /^Compare with version \d+$/ }));
    const dialog = await screen.findByRole("dialog", { name: /^Your folder and version \d+$/ });
    expect(dialog).toHaveTextContent("Missing from your folder1 fileYou choose");
    await user.click(within(dialog).getByRole("button", { name: "Keep mine for it" }));
    const use = within(dialog).getByRole("button", { name: "Use this folder" });
    expect(use).toBeDisabled();
    await user.click(within(dialog).getByRole("radio", { name: /I removed it on purpose/ }));
    await user.click(use);

    const [, , , , choices, absent] = useFolder.mock.calls[0] ?? [];
    expect(Object.values(choices ?? {})).toEqual(["keep-mine"]);
    expect(absent).toEqual({ choice: "keep-removed", files: [expect.any(String)] });
    expect(await pane.findByText("Your changes", { selector: "h3" })).toBeInTheDocument();
  });

  it("says so instead of asking when a folder that came back is just as it was", async () => {
    const engine = new MockEngine({ delayScale: 0, returnedFolder: true });
    const { user } = renderApp(studio, engine);
    const original = engine.compareFolder.bind(engine);
    vi.spyOn(engine, "compareFolder").mockImplementation(async (...args) => ({
      ...(await original(...args)),
      reconnected: true,
    }));
    const list = await screen.findByRole("main", { name: "Projects" });
    await user.click(await within(list).findByRole("link", { name: /Northern Lights/ }));
    const pane = await projectPane();
    await user.click(await pane.findByRole("button", { name: /^Compare with version \d+$/ }));

    expect(await screen.findByText(/just as you had it/)).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("uses a missing project's folder under its new name and lists it under that name", async () => {
    const engine = new MockEngine({ delayScale: 0, missingFolder: true });
    const { user } = renderApp(studio, engine);
    const useFolder = vi.spyOn(engine, "useFolder");
    const list = await screen.findByRole("main", { name: "Projects" });
    await user.click(await within(list).findByRole("link", { name: /Ferry Documentary/ }));
    const pane = await projectPane();
    await user.click(await pane.findByRole("button", { name: /Use another folder/ }));

    const choose = await screen.findByRole("dialog", {
      name: "Use another folder for Ferry Documentary",
    });
    expect(
      await within(choose).findByRole("radio", { name: /my edit.*this project’s files/ }),
    ).toBeChecked();
    expect(choose).toHaveTextContent("Everyone else still sees the project as “Ferry Documentary”");
    await user.click(within(choose).getByRole("button", { name: "Use this folder" }));
    const compare = await screen.findByRole("dialog", { name: /^Your folder and version \d+$/ });
    expect(compare).toHaveTextContent("read the folder “Ferry Documentary (my edit)”");
    await user.click(within(compare).getByRole("button", { name: /^Keep mine for/ }));
    await user.click(within(compare).getByRole("button", { name: "Use this folder" }));

    expect(useFolder).toHaveBeenCalledWith(
      "reg-harbour-lane",
      expect.any(String),
      expect.any(Number),
      expect.any(String),
      expect.any(Object),
      null,
      "Ferry Documentary (my edit)",
      expect.any(Function),
    );
    expect(
      await within(list).findByText("In the folder “Ferry Documentary (my edit)”"),
    ).toBeInTheDocument();
  });

  it("offers a folder holding a missing project's files to that project from Add projects", async () => {
    const engine = new MockEngine({ delayScale: 0, missingFolder: true });
    const { user } = renderApp(studio, engine);
    const compareFolder = vi.spyOn(engine, "compareFolder");
    await user.click(await screen.findByRole("button", { name: /Add project/ }));
    const dialog = await screen.findByRole("dialog");
    await user.click(
      await within(dialog).findByRole("button", { name: "Use it for “Ferry Documentary”" }),
    );

    expect(compareFolder).toHaveBeenCalledWith(
      "reg-harbour-lane",
      expect.any(String),
      "Ferry Documentary (my edit)",
      expect.any(Function),
    );
    expect(
      await screen.findByRole("dialog", { name: /^Your folder and version \d+$/ }),
    ).toBeInTheDocument();
  });

  it("goes back to per-file choices after choosing for a folder someone joins with", async () => {
    const { user } = renderApp("#/join");
    await joinSpringCatalogue(user);
    await user.click(await screen.findByRole("link", { name: "Tour Jingle" }));
    const pane = await projectPane();
    await user.click(await pane.findByRole("button", { name: "Compare with the shared version" }));
    const dialog = await screen.findByRole("dialog", { name: "Your folder and version 2" });
    await user.click(within(dialog).getByRole("button", { name: "Next: choose what to keep" }));
    await user.click(within(dialog).getByRole("radio", { name: /Keep mine/ }));
    await user.click(within(dialog).getByRole("button", { name: "Back" }));

    await user.click(within(dialog).getByRole("button", { name: "Next: choose what to keep" }));
    expect(within(dialog).getByRole("radio", { name: /Keep mine/ })).toBeChecked();
  });

  it("shows which files stop a folder from being compared", async () => {
    const { engine, user } = renderApp("#/join");
    vi.spyOn(engine, "compareFolder").mockRejectedValue(
      new EngineError("blocked-by-files", "Some files need your attention first.", [
        { path: "Samples/Hum.wav", reason: "link", otherPath: null },
      ]),
    );
    await joinSpringCatalogue(user);
    await user.click(await screen.findByRole("link", { name: "Tour Jingle" }));
    const pane = await projectPane();
    await user.click(await pane.findByRole("button", { name: "Compare with the shared version" }));

    expect(await pane.findByText("Samples/Hum.wav")).toBeInTheDocument();
    expect(pane.getByText(/can’t be compared until they’re sorted out/)).toBeInTheDocument();
  });

  it("shows a comparison that finishes while another is open only once that one closes", async () => {
    const { engine, user } = renderApp("#/join");
    const finish: Record<string, (c: FolderComparison) => void> = {};
    const original = engine.compareFolder.bind(engine);
    const results: Record<string, FolderComparison> = {};
    vi.spyOn(engine, "compareFolder").mockImplementation(async (register, project) => {
      results[project] = await original(register, project, null, () => undefined);
      return new Promise((resolve) => {
        finish[project] = resolve;
      });
    });
    const useFolder = vi.spyOn(engine, "useFolder");
    await joinSpringCatalogue(user);
    for (const name of ["Tour Jingle", "Press Photos"]) {
      await user.click(await screen.findByRole("link", { name }));
      const pane = await projectPane();
      await user.click(
        await pane.findByRole("button", { name: "Compare with the shared version" }),
      );
    }
    const [jingle = "", photos = ""] = await waitFor(() => {
      const ids = Object.keys(results);
      expect(ids).toHaveLength(2);
      return ids;
    });
    const release = (project: string) => {
      const done = finish[project];
      const result = results[project];
      if (!done || !result) throw new Error(`no comparison of ${project}`);
      act(() => {
        done(result);
      });
    };

    release(jingle);
    const first = await screen.findByRole("dialog", { name: "Your folder and version 2" });
    await user.click(within(first).getByRole("button", { name: "Next: choose what to keep" }));
    await user.click(within(first).getByRole("radio", { name: /Use Alex’s/ }));
    release(photos);
    expect(within(first).getByRole("radio", { name: /Use Alex’s/ })).toBeChecked();
    await user.click(within(first).getByRole("button", { name: "Use this folder" }));
    expect(useFolder).toHaveBeenLastCalledWith(
      "reg-tour",
      jingle,
      2,
      expect.any(String),
      { "Tour Jingle.als": "take-theirs" },
      null,
      null,
      expect.any(Function),
    );

    const second = await screen.findByRole("dialog", { name: "Your folder and version 1" });
    await user.click(within(second).getByRole("button", { name: "Use this folder anyway" }));
    expect(useFolder).toHaveBeenLastCalledWith(
      "reg-tour",
      photos,
      1,
      expect.any(String),
      {},
      null,
      null,
      expect.any(Function),
    );
  });

  it("shows a comparison that finished while the person was on another screen", async () => {
    const { engine, user } = renderApp("#/join");
    const original = engine.compareFolder.bind(engine);
    let release: (() => void) | undefined;
    vi.spyOn(engine, "compareFolder").mockImplementation(async (register, project) => {
      const result = await original(register, project, null, () => undefined);
      return new Promise((resolve) => {
        release = () => {
          resolve(result);
        };
      });
    });
    await joinSpringCatalogue(user);
    await user.click(await screen.findByRole("link", { name: "Tour Jingle" }));
    const pane = await projectPane();
    await user.click(await pane.findByRole("button", { name: "Compare with the shared version" }));
    await waitFor(() => {
      expect(release).toBeDefined();
    });

    act(() => {
      window.location.hash = "#/";
    });
    await screen.findByRole("heading", { name: "Your registers" });
    act(() => {
      release?.();
    });
    act(() => {
      window.location.hash = "#/r/reg-tour";
    });

    expect(
      await screen.findByRole("dialog", { name: "Your folder and version 2" }),
    ).toBeInTheDocument();
  });

  it("walks the owner through creating a register and lets go of the setup code", async () => {
    const { engine, user } = renderApp("#/create");
    const checkSetupCode = vi.spyOn(engine, "checkSetupCode");
    const createRegister = vi.spyOn(engine, "createRegister");
    const choose = vi.spyOn(engine, "chooseFolder");
    await user.click(await screen.findByRole("button", { name: "Start" }));
    expect(screen.getByRole("button", { name: "Next" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Open Google Cloud" }));
    await user.click(await screen.findByRole("button", { name: "Next" }));
    expect(screen.getByRole("button", { name: "Copy command" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "I have the code" }));
    const code = "register-setup1-abcdefghijklmnopqrstuvwxyz";
    await user.type(screen.getByLabelText("Setup code"), code);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    expect(await screen.findByText(/register-k3x9q2mz/)).toBeInTheDocument();
    expect(checkSetupCode).toHaveBeenCalledWith(code, "google");
    expect(screen.queryByLabelText("Setup code")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Next" }));
    await user.type(screen.getByLabelText("Register name"), "Tide Pool");
    await user.type(screen.getByLabelText("Your name"), "Mia");
    await user.click(screen.getByRole("button", { name: "Choose folder…" }));
    await user.selectOptions(
      screen.getByLabelText("Keep projects in the trash for"),
      "Never erase automatically",
    );
    await user.click(await screen.findByRole("button", { name: "Create register" }));
    expect(await screen.findByRole("heading", { name: "Tide Pool" })).toBeInTheDocument();
    const input = createRegister.mock.calls[0]?.[0];
    expect(choose).toHaveBeenCalledWith({ create: input?.attemptId });
    expect(input).toMatchObject({
      name: "Tide Pool",
      myName: "Mia",
      folder: "/Users/mia/Projects/Register",
      trashRetention: "never",
    });
  });

  it("drops the command and checked storage when switching providers", async () => {
    const { user, engine } = renderApp("#/create");
    const forget = vi.spyOn(engine, "forgetSetupCode");
    await setupStep(user, "Google Cloud");
    await user.type(screen.getByLabelText("Setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await screen.findByText("The setup code works.");
    await backToProviders(user);
    await user.click(screen.getByRole("radio", { name: /Amazon Web Services/ }));
    const attemptId = forget.mock.calls[0]?.[0];
    if (attemptId === undefined) throw new Error("The setup check was kept");
    await expect(
      engine.createRegister({
        attemptId,
        name: "Band",
        myName: "Mia",
        folder: "/Band",
        trashRetention: "never",
      }),
    ).rejects.toMatchObject({ kind: "setup-code-invalid" });
    await setupStep(user, "Amazon Web Services");
    expect(screen.queryByRole("button", { name: "Next" })).toBeNull();
    await user.type(screen.getByLabelText("Setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await screen.findByText(/Paste the setup code from Amazon Web Services/);
    expect(screen.queryByRole("button", { name: "Next" })).toBeNull();
  });

  it("ignores a command that arrives after leaving the provider’s page", async () => {
    const { user, engine } = renderApp("#/create");
    await user.click(await screen.findByRole("button", { name: "Start" }));
    await user.click(screen.getByRole("button", { name: "Open Google Cloud" }));
    const open = engine.openStorageSetup.bind(engine);
    const response = delayReply();
    vi.spyOn(engine, "openStorageSetup").mockImplementationOnce(async (...args) => {
      const setup = await open(...args);
      await response.pending;
      return setup;
    });
    await user.click(await screen.findByRole("button", { name: "Open it again" }));
    await user.click(screen.getByRole("button", { name: "Next" }));
    await user.click(screen.getByRole("button", { name: "Back" }));
    await user.click(screen.getByRole("button", { name: "Back" }));
    await user.click(screen.getByRole("radio", { name: /Amazon Web Services/ }));
    await user.click(screen.getByRole("button", { name: "Start" }));
    await response.release();
    expect(screen.getByRole("button", { name: "Next" })).toBeDisabled();
  });

  it("ignores a late recheck even after switching back to the original provider", async () => {
    const { user, engine } = renderApp("#/create");
    await setupStep(user, "Google Cloud");
    await user.type(screen.getByLabelText("Setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await user.click(await screen.findByRole("button", { name: "Use another code" }));
    const check = engine.checkSetupCode.bind(engine);
    const response = delayReply();
    vi.spyOn(engine, "checkSetupCode").mockImplementationOnce(async (...args) => {
      const details = await check(...args);
      await response.pending;
      return details;
    });
    await user.type(screen.getByLabelText("Setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await backToProviders(user);
    await user.click(screen.getByRole("radio", { name: /Amazon Web Services/ }));
    await user.click(screen.getByRole("radio", { name: /Google Cloud/ }));
    await setupStep(user, "Google Cloud");
    await response.release();
    expect(screen.getByLabelText("Setup code")).toHaveValue("");
    expect(screen.queryByRole("button", { name: "Next" })).toBeNull();
  });

  it("lists a register created after Back without leaving the next setup", async () => {
    const { user, engine } = renderApp("#/create");
    const response = delayReply();
    const create = engine.createRegister.bind(engine);
    vi.spyOn(engine, "createRegister").mockImplementationOnce(async (input) => {
      const result = await create(input);
      await response.pending;
      return result;
    });

    await setupStep(user, "Google Cloud");
    await user.type(screen.getByLabelText("Setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await user.click(await screen.findByRole("button", { name: "Next" }));
    await user.type(screen.getByLabelText("Register name"), "Tide Pool");
    await user.type(screen.getByLabelText("Your name"), "Mia");
    await user.click(screen.getByRole("button", { name: "Choose folder…" }));
    await user.click(await screen.findByRole("button", { name: "Create register" }));
    await user.click(screen.getByRole("link", { name: "Back" }));
    await screen.findByRole("link", { name: "Tide Pool" });
    await user.click(screen.getByRole("link", { name: /Create a register/ }));
    await setupStep(user, "Google Cloud");
    await user.type(screen.getByLabelText("Setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await screen.findByText("The setup code works.");
    await response.release();

    expect(screen.getByText("The setup code works.")).toBeInTheDocument();
    expect(window.location.hash).toBe("#/create");
  });

  it("creates a trial register without checking a setup code", async () => {
    const engine = new MockEngine({ delayScale: 0, trial: true });
    const { user } = renderApp("#/create", engine, await engine.appInfo());
    await user.type(await screen.findByLabelText("Register name"), "Band");
    await user.type(screen.getByLabelText("Your name"), "Mia");
    await user.click(screen.getByRole("button", { name: "Choose folder…" }));
    await user.click(await screen.findByRole("button", { name: "Create register" }));
    expect(await screen.findByRole("heading", { name: "Band" })).toBeInTheDocument();
  });

  it("sets up Amazon storage with Amazon’s own steps and setup code", async () => {
    const { engine, user } = renderApp("#/create");
    const openStorageSetup = vi.spyOn(engine, "openStorageSetup");
    await user.click(await screen.findByRole("radio", { name: /Amazon Web Services/ }));
    expect(screen.getByText(/keeps no record of who changed which file/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Start" }));
    await user.type(screen.getByLabelText("This computer’s name"), "Mia’s laptop");
    await user.click(screen.getByRole("button", { name: "Open Amazon Web Services" }));
    expect(openStorageSetup).toHaveBeenCalledWith("amazon", "Mia’s laptop");
    await user.click(await screen.findByRole("button", { name: "Next" }));
    expect(screen.getByText(/still on Amazon’s free plan/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "I have the code" }));
    expect(screen.getByText(/It starts with “register-setup2-”/)).toBeInTheDocument();
    await user.type(
      screen.getByLabelText("Setup code"),
      "register-setup2-abcdefghijklmnopqrstuvwxyz",
    );
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    expect(await screen.findByText(/with Amazon Web Services/)).toBeInTheDocument();
  });

  it("invites with a generated passphrase and removes a member’s access", async () => {
    const { engine, user } = renderApp(`${studio}/people`);
    const copyInvite = vi.spyOn(engine, "copyInvite");
    const forget = vi.spyOn(engine, "forgetCreatedInvite");
    await user.click(await screen.findByRole("button", { name: "Invite someone" }));
    const dialog = await screen.findByRole("dialog", { name: "Invite someone" });
    await user.type(within(dialog).getByLabelText("Their name"), "Robin");
    expect(within(dialog).getByRole("checkbox", { name: /passphrase/ })).toBeChecked();
    await user.click(within(dialog).getByRole("button", { name: "Make invite" }));
    const ready = await screen.findByRole("dialog", { name: "Invite for Robin" });
    expect(within(ready).getByRole("region", { name: "Passphrase" })).toHaveTextContent(
      /[a-z2-9]{4}-[a-z2-9]{4}-[a-z2-9]{4}-[a-z2-9]{4}/,
    );
    await user.click(within(ready).getByRole("button", { name: "Copy invite code" }));
    expect(copyInvite).toHaveBeenCalledWith("code");
    await user.click(within(ready).getByRole("button", { name: "Done" }));
    expect(forget).toHaveBeenCalled();
    const people = screen.getByRole("main", { name: "People" });
    expect(await within(people).findByText("Robin")).toBeInTheDocument();

    await user.click(within(people).getByRole("button", { name: "Remove access: Alex" }));
    const confirm = await screen.findByRole("dialog", { name: "Remove Alex’s access?" });
    expect(confirm).toHaveTextContent("nothing is removed from Alex’s computer");
    await user.click(within(confirm).getByRole("button", { name: "Remove access" }));
    await screen.findByText("Alex no longer has access to Harbour Lane Studio.");
    expect(within(people).queryByText("Alex")).not.toBeInTheDocument();
  });

  it("says what an unprotected code allows when the passphrase is turned off", async () => {
    const { user } = renderApp(`${studio}/people`);
    await user.click(await screen.findByRole("button", { name: "Invite someone" }));
    const dialog = await screen.findByRole("dialog", { name: "Invite someone" });
    await user.type(within(dialog).getByLabelText("Their name"), "Robin");
    await user.click(within(dialog).getByRole("checkbox", { name: /passphrase/ }));
    expect(dialog).toHaveTextContent("anyone who gets the code can join");
    await user.click(within(dialog).getByRole("button", { name: "Make invite" }));
    const ready = await screen.findByRole("dialog", { name: "Invite for Robin" });
    expect(within(ready).queryByRole("region", { name: "Passphrase" })).not.toBeInTheDocument();
  });

  it("keeps the owner’s controls from other members", async () => {
    const { user } = renderApp("#/r/reg-film");
    await screen.findByRole("main", { name: "Projects" });
    expect(screen.queryByRole("link", { name: "People" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("link", { name: "Settings" }));
    expect(await screen.findByText(/Only the owner can change this/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Save" })).not.toBeInTheDocument();
  });

  it("shows when a trashed project is erased and erases it on request", async () => {
    const { user } = renderApp(`${studio}/trash`);
    const trash = await screen.findByRole("main", { name: "Trash" });
    expect(within(trash).getByText(/^Erased for good on/)).toBeInTheDocument();
    await user.click(within(trash).getByRole("link", { name: "Old Website Mockups" }));
    await user.click(await (await projectPane()).findByRole("button", { name: "Erase now…" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Erase Old Website Mockups for good?",
    });
    expect(await within(dialog).findByText("Register can’t undo this.")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Erase for good" }));
    expect(await within(trash).findByText("The trash is empty.")).toBeInTheDocument();
  });

  it("says when the online storage can’t be reached", async () => {
    const { engine } = renderApp(studio);
    await screen.findByRole("main", { name: "Projects" });
    act(() => {
      engine.report({
        type: "activity",
        register: "reg-harbour-lane",
        update: { type: "failed", project: null, refused: false, reason: "offline" },
      });
    });
    expect(screen.getByText(/can’t reach the online storage right now/)).toBeInTheDocument();
  });

  it("offers a member the way back when the storage starts refusing their access", async () => {
    const { engine } = renderApp("#/r/reg-film");
    await screen.findByRole("main", { name: "Projects" });
    vi.spyOn(engine, "listProjects").mockRejectedValue(new EngineError("access-denied", "refused"));
    act(() => {
      engine.report({
        type: "activity",
        register: "reg-film",
        update: { type: "failed", project: null, refused: true, reason: "refused" },
      });
    });
    expect(
      await screen.findByRole("link", { name: "Join again with a new invite code…" }),
    ).toBeInTheDocument();
    expect(screen.queryByText(/can’t reach the online storage/)).not.toBeInTheDocument();
  });

  it("offers an owner the way back when the storage refuses their access", async () => {
    const engine = new MockEngine({ delayScale: 0 });
    vi.spyOn(engine, "listProjects").mockRejectedValue(new EngineError("access-denied", "refused"));
    renderApp(studio, engine);
    expect(await screen.findByRole("link", { name: "Replace owner access" })).toBeInTheDocument();
  });

  it("tries again by itself while access is not active yet", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const engine = new MockEngine({ delayScale: 0 });
      const soon = "Your access isn’t active yet.";
      vi.spyOn(engine, "listProjects").mockRejectedValueOnce(
        new EngineError("access-not-active", soon),
      );
      renderApp("#/r/reg-film", engine);
      expect(await screen.findByText(soon)).toBeInTheDocument();
      expect(screen.queryByRole("link", { name: /Join again/ })).not.toBeInTheDocument();
      await act(() => vi.advanceTimersByTimeAsync(15_000));
      expect(await screen.findByRole("main", { name: "Projects" })).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("tells about others’ work inside and goes where a clicked notification leads", async () => {
    const { engine, user } = renderApp(studio);
    await screen.findByRole("main", { name: "Projects" });
    const sam = {
      member: { id: "mem-sam", name: "Sam" },
      since: new Date().toISOString(),
      elsewhere: false,
    };
    act(() => {
      engine.report({
        type: "notice",
        register: "reg-harbour-lane",
        notice: { kind: "both-changing", project: "prj-1", name: "Midnight Drive", others: [sam] },
      });
    });
    const notices = within(await screen.findByRole("status", { name: "Notices" }));
    expect(notices.getByText("Sam is also changing Midnight Drive")).toBeInTheDocument();
    await user.click(notices.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("status", { name: "Notices" })).not.toBeInTheDocument();

    act(() => {
      engine.report({
        type: "show",
        target: { register: "reg-harbour-lane", project: "prj-5" },
      });
    });
    expect(
      await (await projectPane()).findByRole("heading", { name: "Northern Lights" }),
    ).toBeInTheDocument();
  });

  it("lets the person turn system notifications off", async () => {
    const { engine, user } = renderApp(`${studio}/settings`);
    const setNotifications = vi.spyOn(engine, "setNotifications");
    await user.click(
      await screen.findByRole("checkbox", {
        name: /Notify me while Register is in the background/,
      }),
    );
    expect(setNotifications).toHaveBeenCalledWith(false);
    expect(await screen.findByRole("checkbox", { name: /Notify me/ })).not.toBeChecked();
  });

  it("leads an owner without access to a new setup code that the window lets go of", async () => {
    const { engine, user } = renderApp("#/");
    const check = vi.spyOn(engine, "checkOwnerSetupCode");
    const replace = vi.spyOn(engine, "replaceOwnerAccess");
    await user.click(await screen.findByRole("link", { name: "Replace owner access…" }));
    await user.click(await screen.findByRole("button", { name: "Open Google Cloud" }));
    expect(await screen.findByText(/--replace-owner-key register-k3x9q2mz/)).toBeInTheDocument();
    await user.type(
      screen.getByLabelText("New setup code"),
      "register-setup1-abcdefghijklmnopqrstuvwxyz",
    );
    await user.click(screen.getByRole("button", { name: "Replace owner access" }));

    const folder = "/Users/mia/Registers/Tour Mixes";
    expect(check).toHaveBeenCalledWith(folder, "register-setup1-abcdefghijklmnopqrstuvwxyz");
    expect(replace).toHaveBeenCalledWith(expect.any(Number), folder);
    expect(await screen.findByRole("heading", { name: "Tour Mixes" })).toBeInTheDocument();
    expect(screen.queryByLabelText("New setup code")).not.toBeInTheDocument();
  });

  it("retries saving owner access with the same checked code", async () => {
    const { user, engine } = renderApp("#/");
    const check = vi.spyOn(engine, "checkOwnerSetupCode");
    const replace = vi
      .spyOn(engine, "replaceOwnerAccess")
      .mockRejectedValueOnce(new EngineError("offline", "Try later."));
    await user.click(await screen.findByRole("link", { name: "Replace owner access…" }));
    await user.type(await screen.findByLabelText("New setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Replace owner access" }));
    await user.click(await screen.findByRole("button", { name: "Try again" }));
    await screen.findByRole("heading", { name: "Tour Mixes" });
    expect(check).toHaveBeenCalledOnce();
    expect(replace.mock.calls[1]).toEqual(replace.mock.calls[0]);
  });

  it("drops a replacement check returned after Back before saving access", async () => {
    const { user, engine } = renderApp("#/");
    const response = delayReply();
    vi.spyOn(engine, "checkOwnerSetupCode").mockImplementationOnce(async () => {
      await response.pending;
      return 42;
    });
    const forget = vi.spyOn(engine, "forgetSetupCode");
    const replace = vi.spyOn(engine, "replaceOwnerAccess");
    await user.click(await screen.findByRole("link", { name: "Replace owner access…" }));
    await user.type(await screen.findByLabelText("New setup code"), previewGoogleCode);
    await user.click(screen.getByRole("button", { name: "Replace owner access" }));
    await user.click(screen.getByRole("link", { name: "Back" }));
    await screen.findByRole("link", { name: "Harbour Lane Studio" });
    await response.release();
    expect(forget).toHaveBeenCalledWith(42);
    expect(replace).not.toHaveBeenCalled();
  });

  it("replaces owner access with the steps of the register’s own provider", async () => {
    const { engine, user } = renderApp("#/");
    const amazon = {
      provider: "amazon" as const,
      url: "https://console.aws.amazon.com/cloudshell/home",
      command: "bash -c … register-setup --add-device register-k3x9q2mz7ab4 --name U3R1ZGlvIGlNYWM",
    };
    vi.spyOn(engine, "ownerAccessSteps").mockResolvedValue(amazon);
    const open = vi.spyOn(engine, "openOwnerAccessSetup").mockResolvedValue(amazon);
    await user.click(await screen.findByRole("link", { name: "Replace owner access…" }));
    expect(await screen.findByText(/the Amazon account you created/)).toBeInTheDocument();
    const opener = screen.getByRole("button", { name: "Open Amazon Web Services" });
    expect(opener).toBeDisabled();
    await user.click(screen.getByRole("radio", { name: /Keep their owner access/ }));
    await user.type(screen.getByLabelText("This computer’s name"), "Studio iMac");
    await user.click(opener);

    expect(open).toHaveBeenCalledWith("/Users/mia/Registers/Tour Mixes", "add-one", "Studio iMac");
    expect(await screen.findByText(/--add-device register-k3x9q2mz7ab4/)).toBeInTheDocument();
    expect(screen.getByText(/your other computers keep theirs/)).toBeInTheDocument();
    expect(screen.getByText(/It starts with “register-setup2-”/)).toBeInTheDocument();
  });

  it("lets a member without access join again into the same folder", async () => {
    const { engine, user } = renderApp("#/");
    const check = vi.spyOn(engine, "checkInvite");
    const joinAgain = vi.spyOn(engine, "joinAgain");
    await user.click(
      await screen.findByRole("link", { name: "Join again with a new invite code…" }),
    );
    await user.type(screen.getByLabelText("Invite code"), "register1-abcdefghijklmnopqrstuvwxyz");
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await user.click(await screen.findByRole("button", { name: "Join again" }));

    expect(joinAgain).toHaveBeenCalledWith(
      check.mock.calls[0]?.[0],
      "/Users/mia/Registers/Spring Catalogue",
    );
    expect(await screen.findByRole("heading", { name: "Spring Catalogue" })).toBeInTheDocument();
  });

  it("stays on the register list when Join again succeeds after Back", async () => {
    const { engine, user } = renderApp("#/");
    const response = delayReply();
    const join = engine.joinAgain.bind(engine);
    vi.spyOn(engine, "joinAgain").mockImplementation(async (id, folder) => {
      const result = await join(id, folder);
      await response.pending;
      return result;
    });
    const forget = vi.spyOn(engine, "forgetInvite");
    const check = vi.spyOn(engine, "checkInvite");
    await user.click(
      await screen.findByRole("link", { name: "Join again with a new invite code…" }),
    );
    await user.type(screen.getByLabelText("Invite code"), "a synthetic invitation");
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    await user.click(await screen.findByRole("button", { name: "Join again" }));
    await user.click(screen.getByRole("link", { name: "Back" }));
    await screen.findByRole("link", { name: "Spring Catalogue" });
    expect(forget).toHaveBeenCalledWith(check.mock.calls[0]?.[0]);
    await response.release();

    expect(window.location.hash).toBe("#/");
    expect(screen.queryByText("You joined Spring Catalogue again.")).toBeNull();
  });

  it("warns before asking for a setup code, then opens the owner’s register as the name they chose", async () => {
    const { engine, user } = renderApp("#/open-own");
    const openAsOwner = vi.spyOn(engine, "openAsOwner");
    const check = vi.spyOn(engine, "checkOwnedSetupCode");
    const forget = vi.spyOn(engine, "forgetOwnedCheck");
    const main = within(await screen.findByRole("main"));
    const warning = main.getByText(/Only paste a setup code you made yourself/);
    const codeField = main.getByLabelText("Setup code");
    expect(
      warning.compareDocumentPosition(codeField) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(main.getByText(/ends your owner access on every other computer/)).toBeInTheDocument();

    await user.type(codeField, "register-setup1-abcdefghijklmnopqrstuvwxyz");
    await user.click(main.getByRole("button", { name: "Check the code" }));
    await user.click(await main.findByRole("button", { name: "Choose folder…" }));
    const open = main.getByRole("button", { name: "Open Riverside Sessions" });
    expect(open).toBeDisabled();
    await user.click(main.getByRole("radio", { name: /Mia.*23 versions/ }));
    await user.click(open);

    expect(await screen.findByRole("heading", { name: "Riverside Sessions" })).toBeInTheDocument();
    expect(openAsOwner).toHaveBeenCalledWith(
      check.mock.calls[0]?.[0],
      { kind: "known", member: "mem-mia" },
      "/Users/mia/Projects/Register",
    );
    expect(forget).not.toHaveBeenCalled();
  });

  it("discards the pending owner check when going Back", async () => {
    const { engine, user } = renderApp("#/open-own");
    vi.spyOn(engine, "beginOwnedCheck").mockResolvedValue(71);
    const check = vi
      .spyOn(engine, "checkOwnedSetupCode")
      .mockImplementation(() => new Promise(() => {}));
    const forget = vi.spyOn(engine, "forgetOwnedCheck");
    await user.type(await screen.findByLabelText("Setup code"), "example");
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    expect(check).toHaveBeenCalledWith(71);
    await user.click(screen.getByRole("link", { name: "Back" }));
    await waitFor(() => {
      expect(forget).toHaveBeenCalledWith(71);
    });
  });

  it("asks for the original folder when finishing an interrupted owner opening", async () => {
    const { engine, user } = renderApp("#/open-own");
    vi.spyOn(engine, "beginOwnedCheck").mockResolvedValue(71);
    vi.spyOn(engine, "checkOwnedSetupCode").mockResolvedValue({
      checkId: 71,
      needsPendingFolder: true,
      registerName: "Studio",
      storage: { provider: "google", name: "Studio", host: "example.invalid" },
      identities: [],
      storageProblems: [],
      membersConfirmed: true,
    });
    await user.type(await screen.findByLabelText("Setup code"), "example");
    await user.click(screen.getByRole("button", { name: "Check the code" }));
    expect(
      await screen.findByText(/choose the same folder you chose last time/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Choose an empty folder/)).toBeNull();
  });

  it("finds an owner’s register in a trial without a setup code", async () => {
    window.location.hash = "#/open-own";
    const app = {
      trial: true,
      version: "0.1.0",
      checksForUpdates: false,
      savesPrivateFiles: true,
      computerName: null,
    };
    render(
      <EngineProvider engine={new MockEngine({ delayScale: 0, trial: true })} app={app}>
        <TasksProvider>
          <App />
        </TasksProvider>
      </EngineProvider>,
    );
    const user = userEvent.setup();
    const main = within(await screen.findByRole("main"));
    expect(await main.findByText("In this trial no setup code is needed.")).toBeInTheDocument();
    expect(main.queryByLabelText("Setup code")).toBeNull();
    await user.click(main.getByRole("button", { name: "Look for the register" }));

    expect(
      await main.findByRole("heading", { name: "Who are you in this register?" }),
    ).toBeInTheDocument();
  });

  it("opens an owner’s Amazon register on one more computer, keeping the others", async () => {
    const { engine, user } = renderApp("#/open-own");
    const openSetup = vi.spyOn(engine, "openOwnedRegisterSetup");
    const main = within(await screen.findByRole("main"));
    await user.click(main.getByRole("radio", { name: /Amazon Web Services/ }));
    await user.click(main.getByRole("radio", { name: /Keep their owner access/ }));
    expect(main.getByText(/Your other computers keep their owner access/)).toBeInTheDocument();
    expect(main.queryByText(/ends your owner access on every other computer/)).toBeNull();
    await user.click(main.getByRole("button", { name: "Open Amazon Web Services" }));

    expect(openSetup).toHaveBeenCalledWith("amazon", "add-one", null);
    expect(await main.findByText(/--add-device/)).toBeInTheDocument();
    await user.type(
      main.getByLabelText("Setup code"),
      "register-setup2-abcdefghijklmnopqrstuvwxyz",
    );
    await user.click(main.getByRole("button", { name: "Check the code" }));
    expect(await main.findByText(/with Amazon Web Services/)).toBeInTheDocument();
  });

  it("lists the owner’s computers at Amazon and ends another after saying what that does", async () => {
    const engine = new MockEngine({ delayScale: 0, amazon: true });
    const { user } = renderApp(`${studio}/settings`, engine);
    const section = within(
      (await screen.findByRole("heading", { name: "Your computers as owner" })).closest(
        "section",
      ) as HTMLElement,
    );
    expect(await section.findByText("Studio iMac")).toBeInTheDocument();
    expect(section.getByText("This computer")).toBeInTheDocument();
    await user.click(section.getByRole("button", { name: "End owner access: Studio iMac" }));

    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText(/within a minute/)).toBeInTheDocument();
    expect(dialog.getByText(/Lost or stolen\?/)).toBeInTheDocument();
    await user.click(dialog.getByRole("button", { name: "End owner access" }));

    await waitFor(() => {
      expect(section.queryByText("Studio iMac")).toBeNull();
    });
  });

  it("stops using this computer as owner only after saying what follows", async () => {
    const engine = new MockEngine({ delayScale: 0, amazon: true });
    const end = vi.spyOn(engine, "endOwnerDevice");
    const { user } = renderApp(`${studio}/settings`, engine);
    await user.click(
      await screen.findByRole("button", { name: "Stop using this computer as owner" }),
    );

    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText(/your other computers keep their owner access/)).toBeInTheDocument();
    expect(dialog.getByText(/keep your other computers’ owner access/)).toBeInTheDocument();
    await user.click(dialog.getByRole("button", { name: "Stop using it as owner" }));

    expect(end).toHaveBeenCalledWith("reg-harbour-lane", "o-k3x9q2mzab");
    expect(await screen.findByRole("heading", { name: "Your registers" })).toBeInTheDocument();
    expect(screen.getAllByRole("link", { name: "Replace owner access…" })).toHaveLength(2);
  });

  it("says plainly where the storage can’t show the owner’s computers", async () => {
    renderApp(`${studio}/settings`);

    expect(
      await screen.findByText("Google Cloud can’t show your computers as owner yet."),
    ).toBeInTheDocument();
  });

  it("names another computer without a name by when it was added, never as this computer", async () => {
    const engine = new MockEngine({ delayScale: 0, amazon: true });
    vi.spyOn(engine, "ownerDevices").mockResolvedValue({
      devices: [
        {
          id: "o-this",
          name: "Mia’s MacBook Pro",
          added: "2026-05-10T09:00:00Z",
          thisComputer: true,
        },
        { id: "o-other", name: null, added: "2026-11-02T09:00:00Z", thisComputer: false },
      ],
      endingTakesEffect: "within-a-minute",
    });
    const { user } = renderApp(`${studio}/settings`, engine);
    await user.click(
      await screen.findByRole("button", {
        name: /End owner access: the computer without a name added Nov 2/,
      }),
    );

    const dialog = within(screen.getByRole("dialog"));
    expect(
      dialog.getByRole("heading", {
        name: "End the owner access of the computer without a name added Nov 2?",
      }),
    ).toBeInTheDocument();
    expect(dialog.queryByText(/This computer/)).toBeNull();
  });

  it("won’t open the terminal with a computer name too long for the storage", async () => {
    const { user } = renderApp("#/create");
    await user.click(await screen.findByRole("radio", { name: /Amazon Web Services/ }));
    await user.click(screen.getByRole("button", { name: "Start" }));
    await user.type(screen.getByLabelText("This computer’s name"), "é".repeat(51));

    expect(screen.getByText(/too long for the online storage/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open Amazon Web Services" })).toBeDisabled();
  });
});
