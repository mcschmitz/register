import { Archive, CircleAlert, CircleCheck, Undo2 } from "lucide-react";
import { useState } from "react";
import { useEngine, useLive } from "../engine/context";
import type { ProjectSummary, RegisterInfo } from "../engine/types";
import { formatSize, plural } from "../format";
import { FileList, Modal, Notice, ProgressBar, Skeleton, errorMessage } from "../ui/ui";
import { NoteField } from "./NoteField";
import { useOperation } from "./useOperation";

export function RestoreDialog({
  register,
  project,
  version,
  onClose,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  version: number;
  onClose: () => void;
}) {
  const engine = useEngine();
  const preview = useLive(
    (e) => e.previewRestore(register.id, project.id, version),
    `restore:${project.id}:${version}`,
  );
  const operation = useOperation(project.id, "restore");
  const [message, setMessage] = useState(`Back to version ${version}`);
  const ready = preview.state === "ready" ? preview.data : null;
  const busy = Boolean(operation.running);
  const next = project.latest.number + 1;

  return (
    <Modal
      title={`Restore version ${version}?`}
      onClose={onClose}
      wide
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            {busy ? "Hide" : "Cancel"}
          </button>
          <button
            type="button"
            className="button button-primary"
            disabled={!ready || busy || !message.trim()}
            onClick={() => {
              operation.start(
                (onProgress) =>
                  engine.restore(register.id, project.id, version, message.trim(), onProgress),
                {
                  message: (restored) =>
                    (restored.published
                      ? `${project.name}: version ${version} is back, shared as version ${restored.version.number}.`
                      : `${project.name}: your folder matches version ${version} again.`) +
                    (restored.backup ? " Your replaced changes are in Backups." : ""),
                  then: onClose,
                },
                (error) => `Couldn’t restore ${project.name}. ${errorMessage(error)}`,
              );
            }}
          >
            <Undo2 aria-hidden size={18} />
            Restore version {version}
          </button>
        </>
      }
    >
      {!ready ? (
        <Skeleton lines={4} />
      ) : (
        <>
          {ready.publishes ? (
            <p>
              Your folder goes back to how it was in version {version}, and everyone gets that as{" "}
              <strong>version {next}</strong>. Nothing is lost: all versions stay in the history.
            </p>
          ) : (
            <p>
              The latest version already has the content of version {version}, so nothing new is
              shared. Only your folder changes.
            </p>
          )}
          {ready.changes.length > 0 ? (
            <section className="preview-section">
              <h3>What changes in your folder</h3>
              <FileList changes={ready.changes} />
              {ready.downloadBytes > 0 && (
                <p className="muted small">{formatSize(ready.downloadBytes)} to download</p>
              )}
            </section>
          ) : (
            <Notice tone="info" icon={CircleCheck}>
              Your folder already matches version {version}.
            </Notice>
          )}
          {ready.backedUp.length > 0 && (
            <Notice tone="warn" icon={Archive}>
              You have unshared changes to {plural(ready.backedUp.length, "file")}. They’re put
              aside first, so you can still get them back from Backups.
            </Notice>
          )}
          {ready.publishes && (
            <NoteField
              label="Note for the new version"
              value={message}
              disabled={busy}
              onChange={setMessage}
            />
          )}
        </>
      )}
      {operation.running && <ProgressBar progress={operation.running.progress} label="Restoring" />}
      {operation.error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(operation.error)}
        </Notice>
      )}
    </Modal>
  );
}
