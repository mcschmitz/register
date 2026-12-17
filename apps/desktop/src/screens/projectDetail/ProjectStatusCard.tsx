import { FolderSearch } from "lucide-react";
import { useTasks } from "../../app/tasks";
import type { ProjectDetail as Detail } from "../../engine/projectTypes";
import type { RegisterInfo } from "../../engine/registerTypes";
import { formatDay, formatSize, formatWhen, plural, totalCount } from "../../format";
import { ProgressBar, StatusSymbol, folderNameOf, statusText } from "../../ui/ui";
import { ProjectActivity } from "../ProjectActivity";
import { primaryAction } from "../primaryAction";
import type { Actions } from "../useRegisterActions";

export function ProjectStatusCard({
  register,
  project,
  actions,
}: {
  register: RegisterInfo;
  project: Detail;
  actions: Actions;
}) {
  const task = useTasks().running[project.id];
  const action = primaryAction(project, actions);
  const missing = project.status === "folder-missing";
  return (
    <div className={`status-card status-card-${project.status}`}>
      <StatusSymbol status={project.status} />
      <div className="status-card-text">
        <p className="status-card-label">{statusText[project.status]}</p>
        <StatusExplanation register={register} project={project} />
        <ProjectActivity project={project} detailed />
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
