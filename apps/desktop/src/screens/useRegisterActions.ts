import { useState } from "react";
import { navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import { useEngine } from "../engine/context";
import type { AddingProject, ProjectSummary } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { errorMessage } from "../ui/ui";

export type DialogRequest =
  | { kind: "add" | "invite" }
  | { kind: "cancel-add"; adding: AddingProject }
  | {
      kind: "share" | "update" | "free" | "trash" | "put-back" | "erase";
      project: ProjectSummary;
    }
  | { kind: "restore"; project: ProjectSummary; version: number }
  | { kind: "use-folder"; project: ProjectSummary };

export interface Actions {
  open(request: DialogRequest): void;
  download(project: ProjectSummary): void;
  /** Reads the folder of a project's name and shows how it compares with the shared version;
   * for a project whose folder is missing, `folder` under another name. */
  compare(project: ProjectSummary, folder?: string): void;
  cancelCompare(project: ProjectSummary): void;
  /** Shares a folder an add claimed, after the adds before it. */
  continueAdd(adding: AddingProject): void;
  cancelAdd(adding: AddingProject): void;
  showInFileManager(path: string): void;
}

export function useRegisterActions(register: RegisterInfo, projectId: string | undefined) {
  const engine = useEngine();
  const tasks = useTasks();
  const [opened, setDialog] = useState<DialogRequest | null>(null);
  /** Shared, but maybe not in the list that was last loaded yet. */
  const [added, setAdded] = useState<ReadonlySet<string>>(new Set());
  const actions: Actions = {
    open: setDialog,
    download(project) {
      tasks.start(
        project.id,
        "download",
        (onProgress) => engine.download(register.id, project.id, onProgress),
        {
          done: () => `${project.name} is now on this computer.`,
          failed: (error) => `Couldn’t download ${project.name}. ${errorMessage(error)}`,
        },
      );
    },
    compare(project, folder) {
      tasks.start(
        project.id,
        "compare",
        (onProgress) => engine.compareFolder(register.id, project.id, folder ?? null, onProgress),
        {
          done: (comparison) =>
            !comparison.reconnected
              ? ""
              : folder
                ? `${project.name} uses the folder “${folder}” on this computer now. Everyone else still sees it as “${project.name}”.`
                : `${project.name}’s folder is just as you had it, so it’s the project’s folder again.`,
          failed: (error) => `Couldn’t compare ${project.name}. ${errorMessage(error)}`,
          ignore: (error) => error instanceof EngineError && error.kind === "cancelled",
          then: (comparison) => {
            if (!comparison.reconnected) tasks.holdComparison(register.id, { project, comparison });
          },
        },
      );
    },
    cancelCompare(project) {
      engine.cancelCompare(register.id, project.id).then(
        () => {
          tasks.notify(`Stopped comparing ${project.name}. Its folder is as it was.`);
        },
        (error: unknown) => {
          tasks.notify(errorMessage(error), "problem");
        },
      );
    },
    continueAdd(adding) {
      tasks.start(
        adding.id,
        "add",
        (onProgress) => engine.continueAdd(register.id, adding.id, onProgress),
        {
          done: (project) => `${project.name} is shared with ${register.name}.`,
          failed: (error) => `Couldn’t share ${adding.name}. ${errorMessage(error)}`,
          ignore: (error) =>
            error instanceof EngineError &&
            (error.kind === "cancelled" || error.kind === "project-not-found"),
          then: () => {
            setAdded((all) => new Set(all).add(adding.id));
          },
        },
      );
    },
    cancelAdd(adding) {
      if (projectId === adding.id) navigate({ screen: "register", registerId: register.id });
      engine.cancelAdd(register.id, adding.id).then(
        (cancelled) => {
          tasks.dismissFailure(adding.id);
          if (!cancelled) {
            tasks.notify(`${adding.name} was shared before it could stop, so it stays.`);
            return;
          }
          tasks.notify(`Stopped sharing ${adding.name}. Its folder is as it was.`);
        },
        (error: unknown) => {
          tasks.notify(`Couldn’t stop sharing ${adding.name}. ${errorMessage(error)}`, "problem");
        },
      );
    },
    showInFileManager(path) {
      engine.showInFileManager(path).catch((error: unknown) => {
        tasks.notify(errorMessage(error), "problem");
      });
    },
  };

  return {
    actions,
    added,
    opened,
    close: () => {
      setDialog(null);
    },
  };
}
