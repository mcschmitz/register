import { Folder, FolderCheck } from "lucide-react";
import { useState } from "react";
import { useLive } from "../engine/context";
import type { ProjectSummary } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { formatSize, plural } from "../format";
import { Modal, Skeleton, errorMessage, folderNameOf } from "../ui/ui";

/** Chooses the folder a project whose folder is missing is in now, under another name. */
export function UseFolderDialog({
  register,
  project,
  onClose,
  onUse,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  onClose: () => void;
  onUse: (folder: string) => void;
}) {
  const folders = useLive(
    (e) => e.listFoldersFor(register.id, project.id),
    `folders-for:${project.id}`,
    register.id,
  );
  const [picked, setPicked] = useState<string | null>(null);
  const all = folders.state === "ready" ? folders.data : [];
  const suggested = all.find((folder) => folder.missingProjectId === project.id)?.name ?? null;
  const chosen = picked ?? suggested;

  return (
    <Modal
      title={`Use another folder for ${project.name}`}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="button button-primary"
            disabled={chosen === null}
            onClick={() => {
              if (chosen !== null) onUse(chosen);
            }}
          >
            <FolderCheck aria-hidden size={18} />
            Use this folder
          </button>
        </>
      }
    >
      <p>
        If you renamed “{folderNameOf(project)}”, choose it under its new name. Register first
        checks it against version {project.localVersion}, the version you had; if anything differs
        you see what before anything changes. Nothing is sent.
      </p>
      <p className="muted small">
        Only this computer’s folder is called differently. Everyone else still sees the project as “
        {project.name}”.
      </p>
      {folders.state === "loading" && <Skeleton lines={3} />}
      {folders.state === "error" && <p role="alert">{errorMessage(folders.error)}</p>}
      {folders.state === "ready" && all.length === 0 && (
        <p className="muted">
          There’s no other folder in the register folder it could use. If you moved the folder
          somewhere else, move it back into the register folder first.
        </p>
      )}
      <div className="choice-list" role="radiogroup" aria-label="Folders">
        {all.map((folder) => (
          <label
            key={folder.name}
            className={chosen === folder.name ? "option selected" : "option"}
          >
            <input
              type="radio"
              name="use-folder"
              value={folder.name}
              checked={chosen === folder.name}
              onChange={() => {
                setPicked(folder.name);
              }}
            />
            <Folder aria-hidden size={18} />
            <span>
              <strong>{folder.name}</strong>
              <span className="muted small">
                {plural(folder.fileCount, "file")} · {formatSize(folder.sizeBytes)}
                {folder.missingProjectId === project.id && " · Has this project’s files"}
              </span>
            </span>
          </label>
        ))}
      </div>
    </Modal>
  );
}
