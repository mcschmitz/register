import { CircleAlert, RotateCw } from "lucide-react";
import { type FailedTask, type TaskKind, useTasks } from "../../app/tasks";
import { ProblemList } from "../../dialogs/ProblemList";
import { EngineError } from "../../engine/types";
import { Notice, errorMessage } from "../../ui/ui";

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

export function Failure({ projectId, failure }: { projectId: string; failure: FailedTask }) {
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
