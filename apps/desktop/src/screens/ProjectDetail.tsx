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
  formatClock,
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
import { changingToo, primaryAction } from "./primaryAction";
import type { Actions } from "./RegisterScreen";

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
  const action = primaryAction(project, actions);
  const missing = project.status === "folder-missing";
  const returned = project.status === "folder-returned";
  const folder = missing ? null : project.folder;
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

      <div className={`status-card status-card-${project.status}`}>
        <StatusSymbol status={project.status} />
        <div className="status-card-text">
          <p className="status-card-label">{statusText[project.status]}</p>
          <StatusExplanation register={register} project={project} />
          {project.activity.map((activity) => (
            <p key={activity.member.id} className="activity">
              <span className="activity-dot" aria-hidden />
              {activity.member.name} has been working on this since {formatClock(activity.since)}{" "}
              and hasn’t shared it yet.
            </p>
          ))}
          {changingToo(project) && (
            <p className="activity-overlap">
              You’re changing it too. Whoever shares second will be asked what to keep.
            </p>
          )}
          {task && (
            <ProgressBar
              progress={task.progress}
              label={`Working on ${project.name}`}
              secondsLeft={task.secondsLeft}
              showLeft
            />
          )}
          {task?.kind === "compare" && (
            <div className="button-row">
              <button
                type="button"
                className="button button-small"
                onClick={() => {
                  actions.cancelCompare(project);
                }}
              >
                Stop comparing
              </button>
            </div>
          )}
        </div>
        {!task && action && (
          <div className="status-card-action">
            <button type="button" className="button button-primary" onClick={action.run}>
              <action.icon aria-hidden size={18} />
              {action.label}
            </button>
            {project.status === "local-changes-and-update" && (
              <span className="muted small">Then you can share your changes.</span>
            )}
            {missing && (
              <button
                type="button"
                className="button button-quiet button-small"
                onClick={() => {
                  actions.open({ kind: "use-folder", project });
                }}
              >
                <FolderSearch aria-hidden size={16} />
                Use another folder…
              </button>
            )}
          </div>
        )}
      </div>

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

      {(!trashed || folder || register.isOwner) && (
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
            {trashed && register.isOwner && (
              <button
                type="button"
                className="button button-quiet button-danger"
                disabled={Boolean(task)}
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
      )}
    </>
  );
}

const unfinished: Record<TaskKind, string> = {
  download: "Downloading didn’t finish.",
  compare: "Comparing didn’t finish.",
  "use-folder": "Using your folder didn’t finish.",
  share: "Sharing didn’t finish.",
  update: "Getting the latest version didn’t finish.",
  restore: "Restoring didn’t finish.",
  add: "Sharing didn’t finish.",
  other: "That didn’t work.",
};

function Failure({ projectId, failure }: { projectId: string; failure: FailedTask }) {
  const tasks = useTasks();
  const files = failure.error instanceof EngineError ? failure.error.problems : [];
  return (
    <>
      <Notice tone="problem" icon={CircleAlert}>
        <p>
          <strong>{unfinished[failure.kind]}</strong> {errorMessage(failure.error)}
        </p>
        <div className="button-row">
          {failure.retry && (
            <button
              type="button"
              className="button button-small"
              onClick={() => {
                failure.retry?.();
              }}
            >
              <RotateCw aria-hidden size={16} />
              Try again
            </button>
          )}
          <button
            type="button"
            className="button button-quiet button-small"
            onClick={() => {
              tasks.dismissFailure(projectId);
            }}
          >
            Dismiss
          </button>
        </div>
      </Notice>
      {files.length > 0 && (
        <ProblemList
          problems={files}
          until={
            failure.kind === "compare" || failure.kind === "use-folder"
              ? "Your folder can’t be compared until they’re sorted out."
              : undefined
          }
        />
      )}
    </>
  );
}

function Facts({ register, project }: { register: RegisterInfo; project: Detail }) {
  const latest = project.latest;
  const who = latest.author.id === register.me.id ? "You" : latest.author.name;
  const changed = project.localChanges ? totalCount(project.localChanges) : 0;
  const mine = (() => {
    switch (project.status) {
      case "up-to-date":
        return { value: `Version ${latest.number}`, note: "The same as the shared version" };
      case "update-available":
        return { value: `Version ${project.localVersion}`, note: "A newer version is waiting" };
      case "local-changes":
      case "local-changes-and-update":
        return {
          value: `Version ${project.localVersion} + your changes`,
          note: plural(changed, "changed file"),
        };
      case "not-downloaded":
        return project.existingFolder
          ? { value: "A folder of this name", note: "Not compared with the shared version yet" }
          : { value: "Not downloaded", note: `Needs ${formatSize(latest.sizeBytes)} of space` };
      case "folder-unavailable":
        return { value: "Folder unavailable", note: "Register won’t change it" };
      case "folder-missing":
        return { value: "Folder missing", note: "Nothing is shared or changed" };
      case "folder-returned":
        return {
          value: "A folder of this name",
          note: `Not compared with version ${project.localVersion} yet`,
        };
      case "in-trash":
        if (!project.folder) return { value: "Not downloaded", note: undefined };
        return changed > 0
          ? {
              value: `Version ${project.localVersion} + your changes`,
              note: `${plural(changed, "changed file")} only on this computer`,
            }
          : { value: `Version ${project.localVersion}`, note: "Stays until you free up the space" };
    }
  })();
  return (
    <dl className="facts">
      <div className="fact">
        <dt className="eyebrow">Shared version</dt>
        <dd>
          <span className="fact-value">Version {latest.number}</span>
          <span className="fact-note">
            {who} · {formatWhen(latest.publishedAt ?? latest.createdAt)}
          </span>
        </dd>
      </div>
      <div className="fact">
        <dt className="eyebrow">On this computer</dt>
        <dd>
          <span className="fact-value">{mine.value}</span>
          {mine.note && <span className="fact-note">{mine.note}</span>}
        </dd>
      </div>
    </dl>
  );
}

function StatusExplanation({ register, project }: { register: RegisterInfo; project: Detail }) {
  const latest = project.latest;
  const who = latest.author.id === register.me.id ? "You" : latest.author.name;
  const when = formatWhen(latest.publishedAt ?? latest.createdAt);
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
          <strong>{who}</strong> shared <strong>version {latest.number}</strong> {when}: “
          {latest.message}”. You have version {project.localVersion}.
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
    case "folder-unavailable":
      return (
        <p>
          “{project.link}” is a shortcut to a folder somewhere else, so Register won’t change
          anything inside it. Put the real folder in its place, then Register picks the project up
          again.
        </p>
      );
    case "folder-missing": {
      const folder = folderNameOf(project);
      return (
        <>
          <p>
            There’s no folder “{folder}” in the register folder anymore, so Register can’t see your
            copy of this project.
          </p>
          <p>
            If you renamed or moved it, give it back its old name, “{folder}”, inside the register
            folder. Register then picks the project up again, with any changes you made. Or keep the
            new name: choose <strong>Use another folder</strong> and pick it.
          </p>
          <p>
            If you deleted it, download the project again: version {latest.number} goes into a new
            folder “{project.name}”, and nothing else is touched.
          </p>
        </>
      );
    }
    case "folder-returned": {
      const folder = folderNameOf(project);
      return (
        <>
          <p>
            There’s a folder “{folder}” in the register folder again, but it isn’t what this
            computer had when the folder went missing. It could be your own copy with changes, or
            someone else’s.
          </p>
          <p>
            Compare it with version {project.localVersion}, the version you had, to make sure it’s
            the folder you mean before Register treats its differences as your changes. You see
            what’s the same and what’s different, and choose what to keep. Until then nothing in it
            is shared or changed.
          </p>
        </>
      );
    }
    case "not-downloaded":
      if (project.existingFolder) {
        return (
          <p>
            There’s already a folder called “{project.name}” in your register folder, maybe your own
            copy. Compare it with the shared version to see what’s the same and what’s different.
            Nothing in it changes until you confirm.
          </p>
        );
      }
      return (
        <p>
          This project isn’t on this computer yet. It needs {formatSize(latest.sizeBytes)} of space.
        </p>
      );
    case "in-trash":
      return (
        <p>
          {who} moved this to the trash {when}. Anyone in the register can put it back{" "}
          {project.erasedOn ? (
            <>
              until it’s erased for good on <strong>{formatDay(project.erasedOn)}</strong>.
            </>
          ) : (
            `until ${register.isOwner ? "you erase" : "the owner erases"} it.`
          )}
          {project.folder && " Your copy stays on this computer until you free up the space."}
        </p>
      );
  }
}

function UnreadableItem({ version }: { version: UnreadableVersion }) {
  return (
    <li className="version is-unreadable">
      <span className="avatar avatar-blank" aria-hidden>
        <FileWarning size={14} />
      </span>
      <div className="version-body">
        <div className="version-head">
          <span className="version-number">Version {version.number}</span>
          <span className="muted">
            <time dateTime={version.publishedAt} title={formatFull(version.publishedAt)}>
              {formatWhen(version.publishedAt)}
            </time>
          </span>
        </div>
        <p className="version-message muted">
          Can’t be read here: {version.reason}. The other versions aren’t affected.
        </p>
      </div>
    </li>
  );
}

function VersionItem({
  register,
  version,
  isLatest,
  isLocal,
  canRestore,
  onRestore,
}: {
  register: RegisterInfo;
  version: VersionInfo;
  isLatest: boolean;
  isLocal: boolean;
  canRestore: boolean;
  onRestore: () => void;
}) {
  const mine = version.author.id === register.me.id;
  const shownAt = version.publishedAt ?? version.createdAt;
  return (
    <li className={isLocal ? "version is-local" : "version"}>
      <Avatar member={version.author} />
      <div className="version-body">
        <div className="version-head">
          <span className="version-number">Version {version.number}</span>
          <span className="muted">
            {mine ? "You" : version.author.name} ·{" "}
            <time dateTime={shownAt} title={formatFull(shownAt)}>
              {formatWhen(shownAt)}
            </time>
          </span>
          {isLocal && <span className="tag tag-local">On this computer</span>}
          {version.restoredFrom !== null && !version.deleted && (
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
