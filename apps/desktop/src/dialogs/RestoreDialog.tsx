import { Archive, CircleAlert, CircleCheck, Undo2 } from "lucide-react";
import { useEngine, useLive } from "../engine/context";
import type { ProjectSummary, RegisterSummary } from "../engine/types";
import { formatSize, plural } from "../format";
import { FileList, Modal, Notice, ProgressBar, Skeleton, errorMessage } from "../ui/ui";
import { BackupsLink } from "./BackupsLink";
import { useOperation } from "./useOperation";

export function RestoreDialog({
  register,
  project,
  version,
  onClose,
}: {
  register: RegisterSummary;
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
            disabled={!ready || busy}
            onClick={() => {
              operation.start(
                (onProgress) => engine.restore(register.id, project.id, version, onProgress),
                {
                  message: (restored) =>
                    `${project.name}: version ${version} is back, shared as version ${restored.number}.`,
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
          <p>
            Your folder goes back to how it was in version {version}, and everyone gets that as{" "}
            <strong>version {next}</strong>. Nothing is lost: all versions stay in the history.
          </p>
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
              You have unshared changes to {plural(ready.backedUp.length, "file")}. They go to the
              backup folder first, so you can still get them back.{" "}
              <BackupsLink registerId={register.id} />
            </Notice>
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
