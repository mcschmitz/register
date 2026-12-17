import { Archive, CircleAlert, HardDriveDownload, Send, Trash2, Undo2, X } from "lucide-react";
import { useState } from "react";
import { navigate } from "../app/route";
import { useEngine } from "../engine/context";
import type { AddingProject, ProjectSummary } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { formatSize, plural, totalCount } from "../format";
import { Modal, Notice, errorMessage } from "../ui/ui";
import { NoteField } from "./NoteField";
import { useOperation } from "./useOperation";

export function ConfirmFreeUpSpace({
  register,
  project,
  onClose,
  onShareFirst,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  onClose: () => void;
  onShareFirst: () => void;
}) {
  const engine = useEngine();
  const operation = useOperation(project.id, "other");
  const unshared = project.localChanges ? totalCount(project.localChanges) : 0;
  const canShare = project.status === "local-changes";

  return (
    <Modal
      title="Free up space?"
      onClose={onClose}
      busy={Boolean(operation.running)}
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          {unshared > 0 && canShare && (
            <button type="button" className="button" onClick={onShareFirst}>
              <Send aria-hidden size={18} />
              Share changes first
            </button>
          )}
          <button
            type="button"
            className={unshared > 0 ? "button button-danger-solid" : "button button-primary"}
            disabled={Boolean(operation.running)}
            onClick={() => {
              operation.start(
                () => engine.freeUpSpace(register.id, project.id, unshared > 0),
                {
                  message: (backup) =>
                    `${project.name} is no longer on this computer.` +
                    (backup ? " Your unshared changes are in Backups." : ""),
                  then: onClose,
                },
                (error) => errorMessage(error),
              );
            }}
          >
            <HardDriveDownload aria-hidden size={18} />
            {unshared > 0 ? "Put changes aside and free up space" : "Free up space"}
          </button>
        </>
      }
    >
      <p>
        This removes <strong>{project.name}</strong> from this computer and frees about{" "}
        {formatSize(project.latest.sizeBytes)}.{" "}
        {project.status === "in-trash"
          ? "To download it again later, put it back from the trash first."
          : "It stays shared, and you can download it again any time."}
      </p>
      {unshared > 0 && (
        <Notice tone="warn" icon={Archive}>
          <strong>You have {plural(unshared, "changed file")} nobody else has yet.</strong> They
          won’t be shared. They’re put aside under Backups, where you can still get them.
        </Notice>
      )}
      {operation.error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(operation.error)}
        </Notice>
      )}
    </Modal>
  );
}

export function ConfirmMoveToTrash({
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
  const [message, setMessage] = useState("No longer needed");
  const busy = Boolean(operation.running);

  return (
    <Modal
      title={`Move ${project.name} to the trash?`}
      onClose={onClose}
      busy={busy}
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="button button-danger-solid"
            disabled={busy || !message.trim()}
            onClick={() => {
              operation.start(
                () => engine.moveToTrash(register.id, project.id, message.trim()),
                {
                  message: () => `${project.name} is in the trash.`,
                  then: () => {
                    onClose();
                    navigate({ screen: "register", registerId: register.id });
                  },
                },
                (error) => errorMessage(error),
              );
            }}
          >
            <Trash2 aria-hidden size={18} />
            Move to trash
          </button>
        </>
      }
    >
      <p>
        It disappears from the list for everyone in {register.name}. Anyone can put it back from the
        trash.
      </p>
      <p>Files on computers aren’t touched: everyone’s copy stays until they free up the space.</p>
      <NoteField label="Why?" value={message} disabled={busy} onChange={setMessage} />
      {operation.error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(operation.error)}
        </Notice>
      )}
    </Modal>
  );
}

export function ConfirmPutBack({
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
  const [message, setMessage] = useState("Put back from the trash");
  const busy = Boolean(operation.running);

  return (
    <Modal
      title={`Put ${project.name} back?`}
      onClose={onClose}
      busy={busy}
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="button button-primary"
            disabled={busy || !message.trim()}
            onClick={() => {
              operation.start(
                () => engine.putBack(register.id, project.id, message.trim()),
                {
                  message: () => `${project.name} is back in the list.`,
                  then: () => {
                    onClose();
                    navigate({
                      screen: "register",
                      registerId: register.id,
                      projectId: project.id,
                    });
                  },
                },
                (error) => errorMessage(error),
              );
            }}
          >
            <Undo2 aria-hidden size={18} />
            Put back
          </button>
        </>
      }
    >
      <p>It comes back for everyone in {register.name} as it was before it went to the trash.</p>
      <NoteField label="Note" value={message} disabled={busy} onChange={setMessage} />
      {operation.error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(operation.error)}
        </Notice>
      )}
    </Modal>
  );
}

export function ConfirmCancelAdd({
  adding,
  onClose,
  onConfirm,
}: {
  adding: AddingProject;
  onClose: () => void;
  onConfirm: () => void;
}) {
  return (
    <Modal
      title={`Stop sharing ${adding.name}?`}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            Keep sharing
          </button>
          <button
            type="button"
            className="button button-danger-solid"
            onClick={() => {
              onConfirm();
              onClose();
            }}
          >
            <X aria-hidden size={18} />
            Stop sharing
          </button>
        </>
      }
    >
      <p>
        <strong>{adding.name}</strong> leaves the list, and nobody else gets it. Its folder on this
        computer stays exactly as it is, so you can add it again any time.
      </p>
      <p className="muted small">If you add it again later, all of it is sent once more.</p>
    </Modal>
  );
}
