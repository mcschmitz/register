import { FolderOpen, RotateCw, Send, X } from "lucide-react";
import { href } from "../app/route";
import { useTasks, type FailedTask, type RunningTask } from "../app/tasks";
import type { AddingProject } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { fileManagerName } from "../format";
import { ProgressBar, StatusSymbol, addingText, errorMessage, type AddingStatus } from "../ui/ui";
import type { Actions } from "./useRegisterActions";

export function addingStatus(task?: RunningTask, failure?: FailedTask): AddingStatus {
  if (task)
    return task.progress && task.progress.phase !== "waiting" ? "sharing-first" : "waiting-turn";
  return failure ? "add-failed" : "add-stopped";
}

export function AddingDetail({
  register,
  adding,
  actions,
}: {
  register: RegisterInfo;
  adding: AddingProject;
  actions: Actions;
}) {
  const { running, failed } = useTasks();
  const task = running[adding.id];
  const failure = failed[adding.id];
  const status = addingStatus(task, failure);

  return (
    <section className="detail-pane" aria-label="Project">
      <a
        className="back-link only-narrow"
        href={href({ screen: "register", registerId: register.id })}
      >
        ← All projects
      </a>
      <header className="detail-header">
        <h2 className="detail-title">{adding.name}</h2>
      </header>

      <div className="status-card">
        <StatusSymbol status={status} />
        <div className="status-card-text">
          <p className="status-card-label">{addingText[status]}</p>
          <Explanation register={register} status={status} failure={failure} />
          {status === "sharing-first" && (
            <ProgressBar
              progress={task?.progress}
              label={`Sharing ${adding.name}`}
              secondsLeft={task?.secondsLeft}
              showLeft
            />
          )}
        </div>
        <div className="status-card-action">
          {!task && (
            <button
              type="button"
              className="button button-primary"
              onClick={() => {
                actions.continueAdd(adding);
              }}
            >
              {failure ? <RotateCw aria-hidden size={18} /> : <Send aria-hidden size={18} />}
              {failure ? "Try again" : "Continue sharing"}
            </button>
          )}
          <button
            type="button"
            className="button button-quiet"
            onClick={() => {
              actions.open({ kind: "cancel-add", adding });
            }}
          >
            <X aria-hidden size={18} />
            Cancel sharing
          </button>
        </div>
      </div>

      <section className="detail-section">
        <h3>Note for version 1</h3>
        <p className="version-message">{adding.message}</p>
      </section>

      <section className="detail-section manage">
        <h3>More</h3>
        <div className="button-row">
          <button
            type="button"
            className="button button-quiet"
            onClick={() => {
              actions.showInFileManager(adding.folder);
            }}
          >
            <FolderOpen aria-hidden size={18} />
            Show in {fileManagerName}
          </button>
        </div>
      </section>
    </section>
  );
}

function Explanation({
  register,
  status,
  failure,
}: {
  register: RegisterInfo;
  status: AddingStatus;
  failure?: FailedTask;
}) {
  switch (status) {
    case "sharing-first":
      return (
        <p>
          Everyone in {register.name} gets it once all its files are sent. Until then, only this
          computer knows about it.
        </p>
      );
    case "waiting-turn":
      return (
        <p>
          Projects are sent one at a time, so each one is ready for the others sooner. This one
          starts when the one before it is done.
        </p>
      );
    case "add-stopped":
      return (
        <p>
          Sending stopped before it was done, for example because Register was closed. Continue to
          send the rest; files that were already sent aren’t sent again.
        </p>
      );
    case "add-failed":
      return (
        <p>
          {errorMessage(failure?.error)} Files that were already sent aren’t sent again when you try
          again.
        </p>
      );
  }
}
