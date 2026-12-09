import { CircleAlert, RefreshCw, Send, TriangleAlert } from "lucide-react";
import { useId, useState } from "react";
import { useEngine, useLive } from "../engine/context";
import { EngineError, type ProjectSummary, type RegisterInfo } from "../engine/types";
import { formatSize, plural } from "../format";
import { FileList, Modal, Notice, ProgressBar, Skeleton, errorMessage } from "../ui/ui";
import { ProblemList } from "./ProblemList";
import { ProfileNotes } from "./ProfileNotes";
import { useOperation } from "./useOperation";

export function ShareDialog({
  register,
  project,
  onClose,
  onNeedsUpdate,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  onClose: () => void;
  onNeedsUpdate: () => void;
}) {
  const engine = useEngine();
  const preview = useLive((e) => e.previewShare(register.id, project.id), `share:${project.id}`);
  const operation = useOperation(project.id, "share");
  const [message, setMessage] = useState("");
  const messageId = useId();
  const hintId = useId();

  const ready = preview.state === "ready" ? preview.data : null;
  const blocked = Boolean(ready && ready.problems.length > 0);
  const lostRace =
    operation.error instanceof EngineError && operation.error.kind === "newer-version-exists";

  const share = () => {
    operation.start(
      (onProgress) => engine.share(register.id, project.id, message.trim(), onProgress),
      {
        message: (version) => `${project.name}: version ${version.number} is shared.`,
        then: onClose,
      },
      (error) =>
        error instanceof EngineError && error.kind === "newer-version-exists"
          ? `${project.name}: ${error.message}`
          : `Couldn’t share ${project.name}. ${errorMessage(error)}`,
    );
  };

  return (
    <Modal
      title={`Share changes to ${project.name}`}
      onClose={onClose}
      footer={
        lostRace ? (
          <>
            <button type="button" className="button" onClick={onClose}>
              Later
            </button>
            <button type="button" className="button button-primary" onClick={onNeedsUpdate}>
              <RefreshCw aria-hidden size={18} />
              Get latest
            </button>
          </>
        ) : (
          <>
            <button type="button" className="button" onClick={onClose}>
              {operation.running ? "Hide" : "Cancel"}
            </button>
            <button
              type="submit"
              form="share-form"
              className="button button-primary"
              disabled={!ready || blocked || Boolean(operation.running)}
            >
              <Send aria-hidden size={18} />
              Share as version {ready?.nextVersion ?? ""}
            </button>
          </>
        )
      }
    >
      {!ready ? (
        <Skeleton lines={4} />
      ) : lostRace ? (
        <Notice tone="warn" icon={TriangleAlert}>
          <p>
            <strong>{errorMessage(operation.error)}</strong>
          </p>
          <p>
            Get the latest version first, then share again. Your changes stay in your folder while
            you do.
          </p>
        </Notice>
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
              disabled={Boolean(operation.running)}
              placeholder="For example: shorter intro, new photo on the cover"
              onChange={(event) => {
                setMessage(event.target.value);
              }}
            />
            <span id={hintId} className="muted small">
              Shown next to the version, so everyone knows what’s new.
            </span>
          </div>
          {operation.running && (
            <ProgressBar progress={operation.running.progress} label="Sharing" />
          )}
          {operation.error !== null && (
            <Notice tone="problem" icon={CircleAlert}>
              {errorMessage(operation.error)}
            </Notice>
          )}
        </form>
      )}
    </Modal>
  );
}
