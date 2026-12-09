import { FolderOpen, HardDriveDownload, History, Trash2, Undo2 } from "lucide-react";
import { href } from "../app/route";
import { useTasks } from "../app/tasks";
import { useLive } from "../engine/context";
import type { ProjectDetail as Detail, RegisterSummary, VersionInfo } from "../engine/types";
import {
  daysSince,
  describeCounts,
  fileManagerName,
  formatClock,
  formatFull,
  formatSize,
  formatWhen,
  plural,
  totalCount,
} from "../format";
import { Avatar, FileList, ProgressBar, Skeleton, StatusBadge, errorMessage } from "../ui/ui";
import { primaryAction } from "./primaryAction";
import type { Actions } from "./RegisterScreen";

export function ProjectDetail({
  register,
  projectId,
  inTrash,
  actions,
}: {
  register: RegisterSummary;
  projectId: string;
  inTrash: boolean;
  actions: Actions;
}) {
  const project = useLive((e) => e.getProject(register.id, projectId), `project:${projectId}`);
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
  register: RegisterSummary;
  project: Detail;
  actions: Actions;
}) {
  const { running } = useTasks();
  const task = running[project.id];
  const action = primaryAction(project, actions);
  const onDisk = project.localVersion !== undefined;
  const trashed = project.status === "in-trash";

  return (
    <>
      <header className="detail-header">
        <h2 className="detail-title">{project.name}</h2>
        <StatusBadge status={project.status} />
      </header>

      <div className={`status-card status-card-${project.status}`}>
        <StatusExplanation register={register} project={project} />
        {project.activity
          .filter((a) => a.member.id !== register.me.id)
          .map((activity) => (
            <p key={activity.member.id} className="activity">
              <span className="activity-dot" aria-hidden />
              {activity.member.name} has been working on this since {formatClock(activity.since)}{" "}
              and hasn’t shared it yet.
            </p>
          ))}
        {task ? (
          <ProgressBar progress={task.progress} label={`Working on ${project.name}`} />
        ) : (
          action && (
            <div className="button-row">
              <button type="button" className="button button-primary" onClick={action.run}>
                <action.icon aria-hidden size={18} />
                {action.label}
              </button>
              {project.status === "local-changes-and-update" && (
                <span className="muted small">Then you can share your changes.</span>
              )}
            </div>
          )
        )}
      </div>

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
          {project.versions.map((version) => (
            <VersionItem
              key={version.number}
              register={register}
              version={version}
              isLatest={version.number === project.versions[0]?.number}
              isLocal={version.number === project.localVersion}
              canRestore={!trashed && !task && !version.deleted}
              onRestore={() => {
                actions.open({ kind: "restore", project, version: version.number });
              }}
            />
          ))}
        </ol>
      </section>

      {(!trashed || onDisk) && (
        <section className="detail-section manage">
          <h3>More</h3>
          <div className="button-row">
            {onDisk && (
              <button
                type="button"
                className="button button-quiet"
                onClick={() => {
                  actions.showInFileManager(project);
                }}
              >
                <FolderOpen aria-hidden size={18} />
                Show in {fileManagerName}
              </button>
            )}
            {onDisk && (
              <button
                type="button"
                className="button button-quiet"
                disabled={Boolean(task)}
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
                disabled={Boolean(task)}
                onClick={() => {
                  actions.open({ kind: "trash", project });
                }}
              >
                <Trash2 aria-hidden size={18} />
                Move to trash
              </button>
            )}
          </div>
        </section>
      )}
    </>
  );
}

function StatusExplanation({ register, project }: { register: RegisterSummary; project: Detail }) {
  const latest = project.latest;
  const who = latest.author.id === register.me.id ? "You" : latest.author.name;
  const changed = project.localChanges ? totalCount(project.localChanges) : 0;
  switch (project.status) {
    case "up-to-date":
      return (
        <p>
          You have the latest version, <strong>version {latest.number}</strong>.
        </p>
      );
    case "update-available":
      return (
        <p>
          <strong>{who}</strong> shared <strong>version {latest.number}</strong>{" "}
          {formatWhen(latest.createdAt)}: “{latest.message}”. You have version{" "}
          {project.localVersion}.
        </p>
      );
    case "local-changes":
      return (
        <p>
          You changed {plural(changed, "file")} since version {project.localVersion}. Share them so
          everyone gets them as version {latest.number + 1}.
        </p>
      );
    case "local-changes-and-update":
      return (
        <p>
          <strong>{who}</strong> shared <strong>version {latest.number}</strong> while you were
          working. Get it first; your {plural(changed, "changed file")} stay in your folder.
        </p>
      );
    case "not-downloaded":
      return (
        <p>
          This project isn’t on this computer yet. It needs {formatSize(latest.sizeBytes)} of space.
        </p>
      );
    case "in-trash":
      return (
        <p>
          {trashedBy(register, project)} moved this to the trash{" "}
          {project.trashedAt ? formatWhen(project.trashedAt) : ""}. It will be removed for good in{" "}
          {plural(
            Math.max(
              0,
              register.trashRetentionDays - (project.trashedAt ? daysSince(project.trashedAt) : 0),
            ),
            "day",
          )}{" "}
          unless someone puts it back.
          {project.localVersion !== undefined &&
            " Your copy stays on this computer until you free up the space."}
        </p>
      );
  }
}

function trashedBy(register: RegisterSummary, project: Detail) {
  const author = project.versions[0]?.author;
  return !author || author.id === register.me.id ? "You" : author.name;
}

function VersionItem({
  register,
  version,
  isLatest,
  isLocal,
  canRestore,
  onRestore,
}: {
  register: RegisterSummary;
  version: VersionInfo;
  isLatest: boolean;
  isLocal: boolean;
  canRestore: boolean;
  onRestore: () => void;
}) {
  const mine = version.author.id === register.me.id;
  return (
    <li className={isLocal ? "version is-local" : "version"}>
      <Avatar member={version.author} />
      <div className="version-body">
        <div className="version-head">
          <span className="version-number">Version {version.number}</span>
          <span className="muted">
            {mine ? "You" : version.author.name} ·{" "}
            <time dateTime={version.createdAt} title={formatFull(version.createdAt)}>
              {formatWhen(version.createdAt)}
            </time>
          </span>
          {isLocal && <span className="tag tag-local">On this computer</span>}
          {version.restoredFrom !== undefined && !version.deleted && (
            <span className="tag">
              <Undo2 aria-hidden size={12} /> From version {version.restoredFrom}
            </span>
          )}
        </div>
        <p className="version-message">{version.message}</p>
        {!version.deleted && (
          <p className="muted small">
            {describeCounts(version.changes)} · {formatSize(version.sizeBytes)}
          </p>
        )}
      </div>
      {canRestore && !isLatest && (
        <button
          type="button"
          className="button button-quiet button-small"
          onClick={onRestore}
          aria-label={`Restore version ${version.number}`}
        >
          Restore
        </button>
      )}
    </li>
  );
}
