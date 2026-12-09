import { CircleAlert, Folder, FolderOpen, Send } from "lucide-react";
import { useId, useState } from "react";
import { navigate } from "../app/route";
import { useEngine, useLive } from "../engine/context";
import type { RegisterInfo } from "../engine/types";
import { fileManagerName, formatSize, plural } from "../format";
import { Modal, Notice, ProgressBar, Skeleton, errorMessage } from "../ui/ui";
import { ProblemList } from "./ProblemList";
import { ProfileNotes } from "./ProfileNotes";
import { useOperation } from "./useOperation";

export function AddProjectDialog({
  register,
  onClose,
}: {
  register: RegisterInfo;
  onClose: () => void;
}) {
  const engine = useEngine();
  const folders = useLive((e) => e.listNewFolders(register.id), `new-folders:${register.id}`);
  const [chosen, setChosen] = useState<string | null>(null);
  const [message, setMessage] = useState("First version");
  const operation = useOperation(`add:${register.id}`, "add");
  const messageId = useId();
  const busy = Boolean(operation.running);

  const preview = useLive(
    (e) => (chosen ? e.previewAddProject(register.id, chosen) : Promise.resolve(null)),
    `add-preview:${chosen ?? ""}`,
  );
  const ready = preview.state === "ready" ? preview.data : null;
  const blocked = Boolean(ready && ready.problems.length > 0);

  return (
    <Modal
      title="Add a project"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            {busy ? "Hide" : "Cancel"}
          </button>
          <button
            type="submit"
            form="add-form"
            className="button button-primary"
            disabled={!ready || blocked || busy || !message.trim()}
          >
            <Send aria-hidden size={18} />
            Share as version 1
          </button>
        </>
      }
    >
      <form
        id="add-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (!chosen) return;
          operation.start(
            (onProgress) => engine.addProject(register.id, chosen, message.trim(), onProgress),
            {
              message: (project) => `${project.name} is shared with ${register.name}.`,
              then: (project) => {
                onClose();
                navigate({ screen: "register", registerId: register.id, projectId: project.id });
              },
            },
            (error) => `Couldn’t add ${chosen}. ${errorMessage(error)}`,
          );
        }}
      >
        <p>
          Projects are folders inside <span className="path">{register.folder}</span>. Choose one to
          share with everyone in {register.name}.
        </p>
        {folders.state !== "ready" ? (
          <Skeleton lines={2} />
        ) : folders.data.length === 0 ? (
          <Notice tone="info" icon={FolderOpen}>
            Every folder there is already shared. Move or copy a project folder into it in{" "}
            {fileManagerName}, and it shows up here.
          </Notice>
        ) : (
          <fieldset className="choice-list" disabled={busy}>
            <legend className="field-label">Folder</legend>
            {folders.data.map((folder) => (
              <label
                key={folder.name}
                className={chosen === folder.name ? "option selected" : "option"}
              >
                <input
                  type="radio"
                  name="folder"
                  value={folder.name}
                  checked={chosen === folder.name}
                  onChange={() => {
                    setChosen(folder.name);
                  }}
                />
                <Folder aria-hidden size={18} />
                <span>
                  <strong>{folder.name}</strong>
                  <span className="muted small">
                    {plural(folder.fileCount, "file")} · {formatSize(folder.sizeBytes)}
                  </span>
                </span>
              </label>
            ))}
          </fieldset>
        )}
        {blocked && ready && <ProblemList problems={ready.problems} />}
        {ready && !blocked && <ProfileNotes warnings={ready.warnings} liveSets={ready.liveSets} />}
        {chosen && !blocked && (
          <div className="field">
            <label className="field-label" htmlFor={messageId}>
              A note for the first version
            </label>
            <input
              id={messageId}
              type="text"
              value={message}
              disabled={busy}
              onChange={(event) => {
                setMessage(event.target.value);
              }}
            />
          </div>
        )}
        {operation.running && (
          <ProgressBar progress={operation.running.progress} label="Adding the project" />
        )}
        {operation.error !== null && (
          <Notice tone="problem" icon={CircleAlert}>
            {errorMessage(operation.error)}
          </Notice>
        )}
      </form>
    </Modal>
  );
}
