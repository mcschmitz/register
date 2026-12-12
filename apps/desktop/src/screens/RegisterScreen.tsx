import { CloudOff, FolderPlus, Settings as SettingsIcon, UserPlus, Users } from "lucide-react";
import { useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate, type Route } from "../app/route";
import { useTasks } from "../app/tasks";
import { useEngine, useLive, useUnreachable } from "../engine/context";
import {
  EngineError,
  type AddingProject,
  type FolderComparison,
  type ProjectSummary,
  type RegisterInfo,
} from "../engine/types";
import { AddProjectDialog } from "../dialogs/AddProjectDialog";
import { CompareDialog } from "../dialogs/CompareDialog";
import { UseFolderDialog } from "../dialogs/UseFolderDialog";
import {
  ConfirmCancelAdd,
  ConfirmFreeUpSpace,
  ConfirmMoveToTrash,
  ConfirmPutBack,
} from "../dialogs/ConfirmDialogs";
import { EraseDialog } from "../dialogs/EraseDialog";
import { InviteDialog } from "../dialogs/InviteDialog";
import { RestoreDialog } from "../dialogs/RestoreDialog";
import { ShareDialog } from "../dialogs/ShareDialog";
import { UpdateDialog } from "../dialogs/UpdateDialog";
import { Skeleton, errorMessage } from "../ui/ui";
import { AddingDetail } from "./AddingDetail";
import { Backups } from "./Backups";
import { NotOwner, People } from "./People";
import { ProjectDetail } from "./ProjectDetail";
import { ProjectList } from "./ProjectList";
import { MemberAccessRefused, isMemberAccessRefused } from "./JoinAgain";
import { OwnerAccessRefused, isOwnerAccessRefused } from "./ReplaceOwnerAccess";
import { Settings } from "./Settings";

export type DialogRequest =
  | { kind: "add" | "invite" }
  | { kind: "cancel-add"; adding: AddingProject }
  | {
      kind: "share" | "update" | "free" | "trash" | "put-back" | "erase";
      project: ProjectSummary;
    }
  | { kind: "restore"; project: ProjectSummary; version: number }
  | { kind: "use-folder"; project: ProjectSummary }
  | { kind: "compare"; project: ProjectSummary; comparison: FolderComparison };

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
  const [opened, setDialog] = useState<DialogRequest | null>(null);
  /** Finished comparisons wait with the tasks, one at a time, while another dialog is open. */
  const held = tasks.comparisons[register.id]?.[0];
  const dialog: DialogRequest | null =
    opened ??
    (held ? { kind: "compare", project: held.project, comparison: held.comparison } : null);
  const [invited, setInvited] = useState(0);
  /** Shared, but maybe not in the list that was last loaded yet. */
  const [added, setAdded] = useState<ReadonlySet<string>>(new Set());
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
  const list =
    projects.state === "ready"
      ? { ...projects.data, adding: projects.data.adding.filter((a) => !added.has(a.id)) }
      : null;
  const adding = inTrash ? undefined : list?.adding.find((a) => a.id === projectId);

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

  const close = () => {
    if (opened) setDialog(null);
    else tasks.dropComparison(register.id);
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
      ) : list ? (
        <div className={projectId ? "split has-detail" : "split"}>
          <ProjectList register={register} list={list} selected={projectId} inTrash={inTrash} />
          {adding ? (
            <AddingDetail key={adding.id} register={register} adding={adding} actions={actions} />
          ) : projectId ? (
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
      {dialog?.kind === "use-folder" && (
        <UseFolderDialog
          register={register}
          project={dialog.project}
          onClose={close}
          onUse={(folder) => {
            close();
            actions.compare(dialog.project, folder);
          }}
        />
      )}
      {dialog?.kind === "add" && (
        <AddProjectDialog
          register={register}
          onClose={close}
          onUseFor={(projectId, folder) => {
            const project = list?.projects.find((p) => p.id === projectId);
            close();
            if (!project) return;
            navigate({ screen: "register", registerId: register.id, projectId });
            actions.compare(project, folder);
          }}
          onStarted={(started) => {
            for (const adding of started) actions.continueAdd(adding);
            const first = started[0];
            if (first) {
              navigate({ screen: "register", registerId: register.id, projectId: first.id });
            }
          }}
        />
      )}
      {dialog?.kind === "cancel-add" && (
        <ConfirmCancelAdd
          adding={dialog.adding}
          onClose={close}
          onConfirm={() => {
            actions.cancelAdd(dialog.adding);
          }}
        />
      )}
      {dialog?.kind === "share" && (
        <ShareDialog register={register} project={dialog.project} onClose={close} />
      )}
      {dialog?.kind === "update" && (
        <UpdateDialog register={register} project={dialog.project} onClose={close} />
      )}
      {dialog?.kind === "compare" && (
        <CompareDialog
          key={`${dialog.project.id}:${String(dialog.comparison.targetVersion)}`}
          register={register}
          project={dialog.project}
          comparison={dialog.comparison}
          onClose={close}
        />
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
