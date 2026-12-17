import {
  CircleAlert,
  Eraser,
  FileWarning,
  FolderOpen,
  FolderSearch,
  HardDriveDownload,
  History,
  RotateCw,
  Trash2,
  Undo2,
} from "lucide-react";
import { href } from "../app/route";
import { useTasks, type FailedTask, type TaskKind } from "../app/tasks";
import { useLive } from "../engine/context";
import { ProblemList } from "../dialogs/ProblemList";
import {
  EngineError,
  type ProjectDetail as Detail,
  type RegisterInfo,
  type UnreadableVersion,
  type VersionInfo,
} from "../engine/types";
import {
  describeCounts,
  fileManagerName,
  formatDay,
  formatFull,
  formatSize,
  formatWhen,
  plural,
  totalCount,
} from "../format";
import {
  Avatar,
  FileList,
  Notice,
  ProgressBar,
  Skeleton,
  StatusSymbol,
  errorMessage,
  folderNameOf,
  otherFolderName,
  statusText,
} from "../ui/ui";
import { primaryAction } from "./primaryAction";
import { ProjectActivity } from "./ProjectActivity";
import type { Actions } from "./useRegisterActions";

export function ProjectDetail({
  register,
  projectId,
  inTrash,
  actions,
}: {
  register: RegisterInfo;
  projectId: string;
  inTrash: boolean;
  actions: Actions;
}) {
  const project = useLive(
    (e) => e.getProject(register.id, projectId),
    `project:${projectId}`,
    register.id,
  );
  const back = inTrash
    ? href({ screen: "trash", registerId: register.id })
    : href({ screen: "register", registerId: register.id });

  return (
    <section className="detail-pane" aria-label="Project">
      <a className="back-link only-narrow" href={back}>
        ← {inTrash ? "Trash" : "All projects"}
      </a>
      {project.state === "ready" ? (
        <Loaded register={register} project={project.data} actions={actions} />
      ) : project.state === "error" ? (
        <p role="alert">{errorMessage(project.error)}</p>
      ) : (
        <Skeleton lines={6} />
      )}
    </section>
  );
}

function Loaded({
  register,
  project,
  actions,
}: {
  register: RegisterInfo;
  project: Detail;
  actions: Actions;
}) {
  const { running, failed } = useTasks();
  const task = running[project.id];
  const failure = task ? undefined : failed[project.id];
  const missing = project.status === "folder-missing";
  const returned = project.status === "folder-returned";
  const trashed = project.status === "in-trash";
  const timeline: (VersionInfo | UnreadableVersion)[] = [
    ...project.versions,
    ...project.unreadableVersions,
  ].sort((a, b) => b.number - a.number);

  return (
    <>
      <header className="detail-header">
        <h2 className="detail-title">{project.name}</h2>
        {otherFolderName(project) && (
          <p className="muted small">
            On this computer it’s in the folder “{otherFolderName(project)}”. Everyone else still
            sees it as “{project.name}”.
          </p>
        )}
      </header>

      <Facts register={register} project={project} />

      <ProjectStatusCard register={register} project={project} actions={actions} />

      {failure && <Failure projectId={project.id} failure={failure} />}

      {project.problems.length > 0 && <ProblemList problems={project.problems} />}

      {project.localFileChanges.length > 0 && (
        <section className="detail-section">
          <h3>Your changes</h3>
          <p className="muted small">
            Changed in your folder since version {project.localVersion}. Nobody else has these yet.
          </p>
          <FileList changes={project.localFileChanges} />
        </section>
      )}

      <section className="detail-section">
        <h3>
          <History aria-hidden size={18} /> Versions
        </h3>
        <ol className="timeline">
          {timeline.map((version) =>
            "reason" in version ? (
              <UnreadableItem key={version.number} version={version} />
            ) : (
              <VersionItem
                key={version.number}
                register={register}
                version={version}
                isLatest={version.number === project.latest.number}
                isLocal={!missing && version.number === project.localVersion}
                canRestore={!trashed && !missing && !returned && !task && !version.deleted}
                onRestore={() => {
                  actions.open({ kind: "restore", project, version: version.number });
                }}
              />
            ),
          )}
        </ol>
      </section>

      <ManageProject
        project={project}
        actions={actions}
        isOwner={register.isOwner}
        busy={Boolean(task)}
      />
    </>
  );
}

function ManageProject({
  project,
  actions,
  isOwner,
  busy,
}: {
  project: Detail;
  actions: Actions;
  isOwner: boolean;
  busy: boolean;
}) {
  const folder = project.status === "folder-missing" ? null : project.folder;
  const returned = project.status === "folder-returned";
  const trashed = project.status === "in-trash";
  if (trashed && !folder && !isOwner) return null;
  return (
    <section className="detail-section manage">
      <h3>More</h3>
      <div className="button-row">
        {folder && (
          <button
            type="button"
            className="button button-quiet"
            onClick={() => {
              actions.showInFileManager(folder);
            }}
          >
            <FolderOpen aria-hidden size={18} />
            Show in {fileManagerName}
          </button>
        )}
        {folder && !returned && (
          <button
            type="button"
            className="button button-quiet"
            disabled={busy}
            onClick={() => {
              actions.open({ kind: "free", project });
            }}
          >
            <HardDriveDownload aria-hidden size={18} />
            Free up space
          </button>
        )}
        {!trashed && (
          <button
            type="button"
            className="button button-quiet button-danger"
            disabled={busy}
            onClick={() => {
              actions.open({ kind: "trash", project });
            }}
          >
            <Trash2 aria-hidden size={18} />
            Move to trash
          </button>
        )}
        {trashed && isOwner && (
          <button
            type="button"
            className="button button-quiet button-danger"
            disabled={busy}
            onClick={() => {
              actions.open({ kind: "erase", project });
            }}
          >
            <Eraser aria-hidden size={18} />
            Erase now…
          </button>
        )}
      </div>
    </section>
  );
}
