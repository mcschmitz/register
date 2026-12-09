import { FolderPlus } from "lucide-react";
import { useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate, type Route } from "../app/route";
import { useTasks } from "../app/tasks";
import { useEngine, useLive } from "../engine/context";
import type { ProjectSummary, RegisterSummary } from "../engine/types";
import { AddProjectDialog } from "../dialogs/AddProjectDialog";
import { ConfirmFreeUpSpace, ConfirmMoveToTrash } from "../dialogs/ConfirmDialogs";
import { RestoreDialog } from "../dialogs/RestoreDialog";
import { ShareDialog } from "../dialogs/ShareDialog";
import { UpdateDialog } from "../dialogs/UpdateDialog";
import { Skeleton, errorMessage } from "../ui/ui";
import { ProjectDetail } from "./ProjectDetail";
import { ProjectList } from "./ProjectList";

export type DialogRequest =
  | { kind: "add" }
  | { kind: "share" | "update" | "free" | "trash"; project: ProjectSummary }
  | { kind: "restore"; project: ProjectSummary; version: number };

export interface Actions {
  open(request: DialogRequest): void;
  download(project: ProjectSummary): void;
  putBack(project: ProjectSummary): void;
  showInFileManager(project: ProjectSummary): void;
}

export function RegisterScreen({
  register,
  registers,
  route,
}: {
  register: RegisterSummary;
  registers: RegisterSummary[];
  route: Extract<Route, { screen: "register" | "trash" }>;
}) {
  const engine = useEngine();
  const tasks = useTasks();
  const [dialog, setDialog] = useState<DialogRequest | null>(null);
  const projects = useLive((e) => e.listProjects(register.id), `projects:${register.id}`);
  const inTrash = route.screen === "trash";

  const actions: Actions = {
    open: setDialog,
    download(project) {
      tasks
        .run(project.id, "download", (onProgress) =>
          engine.download(register.id, project.id, onProgress),
        )
        .then(
          () => {
            tasks.notify(`${project.name} is now on this computer.`);
          },
          (error: unknown) => {
            tasks.notify(`Couldn’t download ${project.name}. ${errorMessage(error)}`, "problem");
          },
        );
    },
    putBack(project) {
      tasks
        .run(project.id, "other", () => engine.putBack(register.id, project.id))
        .then(
          () => {
            tasks.notify(`${project.name} is back in the list.`);
            navigate({ screen: "register", registerId: register.id, projectId: project.id });
          },
          (error: unknown) => {
            tasks.notify(errorMessage(error), "problem");
          },
        );
    },
    showInFileManager(project) {
      void engine.showInFileManager(register.id, project.id);
    },
  };

  const close = () => {
    setDialog(null);
  };

  return (
    <>
      <TopBar
        className={route.projectId ? "has-detail" : undefined}
        back={
          registers.length > 1 || inTrash
            ? inTrash
              ? { href: href({ screen: "register", registerId: register.id }), label: "Projects" }
              : { href: href({ screen: "registers" }), label: "Registers" }
            : undefined
        }
        title={<h1 className="topbar-title">{inTrash ? "Trash" : register.name}</h1>}
        actions={
          !inTrash && (
            <button
              type="button"
              className="button button-primary"
              onClick={() => {
                setDialog({ kind: "add" });
              }}
            >
              <FolderPlus aria-hidden size={18} />
              <span className="hide-narrow">Add project</span>
            </button>
          )
        }
      />
      {projects.state === "ready" ? (
        <div className={route.projectId ? "split has-detail" : "split"}>
          <ProjectList
            register={register}
            projects={projects.data}
            selected={route.projectId}
            inTrash={inTrash}
            actions={actions}
          />
          {route.projectId ? (
            <ProjectDetail
              key={route.projectId}
              register={register}
              projectId={route.projectId}
              inTrash={inTrash}
              actions={actions}
            />
          ) : (
            <div className="detail-placeholder muted" aria-hidden>
              Choose a project to see its versions.
            </div>
          )}
        </div>
      ) : projects.state === "error" ? (
        <main className="page">
          <p role="alert">{errorMessage(projects.error)}</p>
        </main>
      ) : (
        <main className="page">
          <Skeleton lines={5} />
        </main>
      )}
      {dialog?.kind === "add" && <AddProjectDialog register={register} onClose={close} />}
      {dialog?.kind === "share" && (
        <ShareDialog
          register={register}
          project={dialog.project}
          onClose={close}
          onNeedsUpdate={() => {
            setDialog({ kind: "update", project: dialog.project });
          }}
        />
      )}
      {dialog?.kind === "update" && (
        <UpdateDialog register={register} project={dialog.project} onClose={close} />
      )}
      {dialog?.kind === "restore" && (
        <RestoreDialog
          register={register}
          project={dialog.project}
          version={dialog.version}
          onClose={close}
        />
      )}
      {dialog?.kind === "free" && (
        <ConfirmFreeUpSpace
          register={register}
          project={dialog.project}
          onClose={close}
          onShareFirst={() => {
            setDialog({ kind: "share", project: dialog.project });
          }}
        />
      )}
      {dialog?.kind === "trash" && (
        <ConfirmMoveToTrash register={register} project={dialog.project} onClose={close} />
      )}
    </>
  );
}
