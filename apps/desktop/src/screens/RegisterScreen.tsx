import { CloudOff, FolderPlus, Settings as SettingsIcon, UserPlus, Users } from "lucide-react";
import { useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, type Route } from "../app/route";
import { useTasks } from "../app/tasks";
import { useEngine, useLive, useUnreachable } from "../engine/context";
import type { ProjectSummary, RegisterInfo } from "../engine/types";
import { AddProjectDialog } from "../dialogs/AddProjectDialog";
import { ConfirmFreeUpSpace, ConfirmMoveToTrash, ConfirmPutBack } from "../dialogs/ConfirmDialogs";
import { EraseDialog } from "../dialogs/EraseDialog";
import { InviteDialog } from "../dialogs/InviteDialog";
import { RestoreDialog } from "../dialogs/RestoreDialog";
import { ShareDialog } from "../dialogs/ShareDialog";
import { UpdateDialog } from "../dialogs/UpdateDialog";
import { Skeleton, errorMessage } from "../ui/ui";
import { Backups } from "./Backups";
import { NotOwner, People } from "./People";
import { ProjectDetail } from "./ProjectDetail";
import { ProjectList } from "./ProjectList";
import { MemberAccessRefused, isMemberAccessRefused } from "./JoinAgain";
import { OwnerAccessRefused, isOwnerAccessRefused } from "./ReplaceOwnerAccess";
import { Settings } from "./Settings";

export type DialogRequest =
  | { kind: "add" | "invite" }
  | {
      kind: "share" | "update" | "free" | "trash" | "put-back" | "erase";
      project: ProjectSummary;
    }
  | { kind: "restore"; project: ProjectSummary; version: number };

export interface Actions {
  open(request: DialogRequest): void;
  download(project: ProjectSummary): void;
  showInFileManager(path: string): void;
}

export function RegisterScreen({
  register,
  showAllRegisters,
  route,
}: {
  register: RegisterInfo;
  showAllRegisters: boolean;
  route: Extract<Route, { screen: "register" | "trash" | "backups" | "people" | "settings" }>;
}) {
  const engine = useEngine();
  const tasks = useTasks();
  const [dialog, setDialog] = useState<DialogRequest | null>(null);
  const [invited, setInvited] = useState(0);
  const projects = useLive(
    (e) => e.listProjects(register.id),
    `projects:${register.id}`,
    register.id,
  );
  const unreachable = useUnreachable(register.id);
  const inTrash = route.screen === "trash";
  const projectId =
    route.screen === "register" || route.screen === "trash" ? route.projectId : undefined;
  const page = route.screen === "register" || route.screen === "trash" ? null : route.screen;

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
    showInFileManager(path) {
      engine.showInFileManager(path).catch((error: unknown) => {
        tasks.notify(errorMessage(error), "problem");
      });
    },
  };

  const close = () => {
    setDialog(null);
  };

  const back =
    route.screen === "register"
      ? showAllRegisters
        ? { href: href({ screen: "registers" }), label: "Registers" }
        : undefined
      : { href: href({ screen: "register", registerId: register.id }), label: "Projects" };
  const titles = { backups: "Backups", people: "People", settings: "Settings" };
  const title = inTrash ? "Trash" : page ? titles[page] : register.name;
  const pageLink = (screen: "people" | "settings", label: string, Icon: typeof Users) => (
    <a
      className="button button-quiet"
      href={href({ screen, registerId: register.id })}
      aria-label={label}
    >
      <Icon aria-hidden size={18} />
      <span className="hide-narrow">{label}</span>
    </a>
  );

  return (
    <>
      <TopBar
        className={projectId ? "has-detail" : undefined}
        back={back}
        title={<h1 className="topbar-title">{title}</h1>}
        actions={
          route.screen === "register" ? (
            <>
              {register.isOwner && pageLink("people", "People", Users)}
              {pageLink("settings", "Settings", SettingsIcon)}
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
            </>
          ) : (
            route.screen === "people" &&
            register.isOwner && (
              <button
                type="button"
                className="button button-primary"
                onClick={() => {
                  setDialog({ kind: "invite" });
                }}
              >
                <UserPlus aria-hidden size={18} />
                <span className="hide-narrow">Invite someone</span>
              </button>
            )
          )
        }
      />
      {unreachable && (
        <p className="connection-note" role="status">
          <CloudOff aria-hidden size={16} />
          Register can’t reach the online storage right now. It keeps trying; check the internet
          connection.
        </p>
      )}
      {route.screen === "backups" ? (
        <Backups register={register} actions={actions} />
      ) : route.screen === "people" ? (
        register.isOwner ? (
          <People register={register} reload={invited} />
        ) : (
          <NotOwner />
        )
      ) : route.screen === "settings" ? (
        <Settings register={register} />
      ) : projects.state === "ready" ? (
        <div className={projectId ? "split has-detail" : "split"}>
          <ProjectList
            register={register}
            list={projects.data}
            selected={projectId}
            inTrash={inTrash}
            actions={actions}
          />
          {projectId ? (
            <ProjectDetail
              key={projectId}
              register={register}
              projectId={projectId}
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
          {isOwnerAccessRefused(register, projects.error) ? (
            <OwnerAccessRefused register={register} />
          ) : isMemberAccessRefused(register, projects.error) ? (
            <MemberAccessRefused register={register} />
          ) : (
            <p role="alert">{errorMessage(projects.error)}</p>
          )}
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
      {dialog?.kind === "erase" && (
        <EraseDialog register={register} project={dialog.project} onClose={close} />
      )}
      {dialog?.kind === "invite" && (
        <InviteDialog
          register={register}
          onClose={close}
          onInvited={() => {
            setInvited((n) => n + 1);
          }}
        />
      )}
      {dialog?.kind === "put-back" && (
        <ConfirmPutBack register={register} project={dialog.project} onClose={close} />
      )}
    </>
  );
}
