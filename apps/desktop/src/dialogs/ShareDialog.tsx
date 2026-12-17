import { Send } from "lucide-react";
import { useId, useState } from "react";
import { useEngine, useLive } from "../engine/context";
import { useTasks } from "../app/tasks";
import type { ProjectSummary } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { formatSize, plural } from "../format";
import { FileList, Modal, Skeleton, errorMessage } from "../ui/ui";
import { ProblemList } from "./ProblemList";
import { ProfileNotes } from "./ProfileNotes";

export function ShareDialog({
  register,
  project,
  onClose,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  onClose: () => void;
}) {
  const engine = useEngine();
  const preview = useLive((e) => e.previewShare(register.id, project.id), `share:${project.id}`);
  const tasks = useTasks();
  const [message, setMessage] = useState("");
  const messageId = useId();
  const hintId = useId();

  const ready = preview.state === "ready" ? preview.data : null;
  const blocked = Boolean(ready && ready.problems.length > 0);

  const share = () => {
    const note = message.trim();
    tasks.start(
      project.id,
      "share",
      (onProgress) => engine.share(register.id, project.id, note, onProgress),
      {
        done: (version) => `${project.name}: version ${version.number} is shared.`,
        failed: (error) =>
          isLostRace(error)
            ? `${project.name}: ${errorMessage(error)}`
            : `Couldn’t share ${project.name}. ${errorMessage(error)}`,
        retryable: (error) => !isLostRace(error),
      },
    );
    onClose();
  };

  return (
    <Modal
      title={`Share changes to ${project.name}`}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button
            type="submit"
            form="share-form"
            className="button button-primary"
            disabled={!ready || blocked}
          >
            <Send aria-hidden size={18} />
            Share as version {ready?.nextVersion ?? ""}
          </button>
        </>
      }
    >
      {!ready ? (
        <Skeleton lines={4} />
      ) : (
        <form
          id="share-form"
          onSubmit={(event) => {
            event.preventDefault();
            if (message.trim()) share();
          }}
        >
          <p>
            Everyone in {register.name} gets these changes as{" "}
            <strong>version {ready.nextVersion}</strong>.
          </p>
          {blocked && <ProblemList problems={ready.problems} />}
          <FileList changes={ready.changes} />
          <ProfileNotes warnings={ready.warnings} liveSets={ready.liveSets} />
          <p className="muted small">
            {plural(ready.changes.length, "file")} · {formatSize(ready.uploadBytes)} to send
          </p>
          <div className="field">
            <label className="field-label" htmlFor={messageId}>
              What did you change?
            </label>
            <textarea
              id={messageId}
              aria-describedby={hintId}
              rows={2}
              required
              value={message}
              placeholder="For example: shorter intro, new photo on the cover"
              onChange={(event) => {
                setMessage(event.target.value);
              }}
            />
            <span id={hintId} className="muted small">
              Shown next to the version, so everyone knows what’s new.
            </span>
          </div>
        </form>
      )}
    </Modal>
  );
}

/** Someone shared a newer version first: getting it, not trying again, is what helps. */
function isLostRace(error: unknown) {
  return error instanceof EngineError && error.kind === "newer-version-exists";
}
