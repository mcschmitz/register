import { CircleAlert, Eraser } from "lucide-react";
import { navigate } from "../app/route";
import { useEngine, useLive } from "../engine/context";
import type { ProjectSummary } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { formatSize, plural } from "../format";
import { Modal, Notice, Skeleton, errorMessage } from "../ui/ui";
import { useOperation } from "./useOperation";

export function EraseDialog({
  register,
  project,
  onClose,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  onClose: () => void;
}) {
  const engine = useEngine();
  const operation = useOperation(project.id, "other");
  const preview = useLive(
    (e) => e.previewErase(register.id, project.id),
    `erase:${register.id}:${project.id}`,
  );
  const busy = Boolean(operation.running);
  const ready = preview.state === "ready" ? preview.data : null;

  return (
    <Modal
      title={`Erase ${project.name} for good?`}
      onClose={onClose}
      busy={busy}
      footer={
        <>
          <button type="button" className="button" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button
            type="button"
            className="button button-danger-solid"
            disabled={busy || !ready}
            onClick={() => {
              operation.start(
                () => engine.erase(register.id, project.id),
                {
                  message: () => `${project.name} was erased for good.`,
                  then: () => {
                    onClose();
                    navigate({ screen: "trash", registerId: register.id });
                  },
                },
                (error) => `Couldn’t erase ${project.name}. ${errorMessage(error)}`,
              );
            }}
          >
            <Eraser aria-hidden size={18} />
            {busy ? "Erasing…" : "Erase for good"}
          </button>
        </>
      }
    >
      {preview.state === "loading" && <Skeleton lines={2} />}
      {preview.state === "error" && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(preview.error)}
        </Notice>
      )}
      {ready && (
        <>
          <p>
            This removes all {plural(ready.versions, "version")} of <strong>{project.name}</strong>{" "}
            from the online storage, for everyone, and frees about {formatSize(ready.freesBytes)}.
            Nobody can put it back from the trash afterwards.
          </p>
          <p>
            <strong>Register can’t undo this.</strong> Files on people’s computers aren’t touched:
            whoever still has a copy keeps it.
          </p>
        </>
      )}
      {operation.error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(operation.error)}
        </Notice>
      )}
    </Modal>
  );
}
