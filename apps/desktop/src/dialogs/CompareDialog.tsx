import { CircleAlert, CircleCheck, FolderCheck, Music } from "lucide-react";
import { useState } from "react";
import { useTasks } from "../app/tasks";
import { useEngine } from "../engine/context";
import type {
  ComparedFile,
  Conflict,
  ConflictChoice,
  FolderComparison,
  ProjectSummary,
  RegisterInfo,
} from "../engine/types";
import { formatSize, plural } from "../format";
import { FileList, Modal, Notice, PathList, errorMessage } from "../ui/ui";
import { ConflictChoices } from "./UpdateDialog";

const LISTED = 30;

export function CompareDialog({
  register,
  project,
  comparison,
  onClose,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  comparison: FolderComparison;
  onClose: () => void;
}) {
  const engine = useEngine();
  const tasks = useTasks();
  const [step, setStep] = useState<"summary" | "conflicts">("summary");
  const [choices, setChoices] = useState<Record<string, ConflictChoice>>({});
  const version = comparison.targetVersion;
  const needsDecision = comparison.conflicts.length > 0 && step === "summary";

  const useFolder = () => {
    tasks.start(
      project.id,
      "use-folder",
      (onProgress) => engine.useFolder(register.id, project.id, version, choices, onProgress),
      {
        done: (applied) =>
          `${project.name} is on this computer at version ${applied.version}. Your own files ` +
          `are under Your changes.` +
          (applied.backup ? " The files you replaced are in Backups." : ""),
        failed: (error) => `Couldn’t use your ${project.name} folder. ${errorMessage(error)}`,
      },
    );
    onClose();
  };

  return (
    <Modal
      title={
        step === "conflicts"
          ? `${plural(comparison.conflicts.length, "file")} different`
          : `Your folder and version ${version}`
      }
      onClose={onClose}
      wide
      footer={
        <>
          {step === "conflicts" ? (
            <button
              type="button"
              className="button"
              onClick={() => {
                setStep("summary");
              }}
            >
              Back
            </button>
          ) : (
            <button type="button" className="button" onClick={onClose}>
              Cancel
            </button>
          )}
          {needsDecision ? (
            <button
              type="button"
              className="button button-primary"
              onClick={() => {
                setStep("conflicts");
              }}
            >
              Next: choose what to keep
            </button>
          ) : (
            <button type="button" className="button button-primary" onClick={useFolder}>
              <FolderCheck aria-hidden size={18} />
              {comparison.inCommon ? "Use this folder" : "Use this folder anyway"}
            </button>
          )}
        </>
      }
    >
      {step === "conflicts" ? (
        <ConflictChoices
          conflicts={comparison.conflicts}
          choices={choices}
          onChange={(path, choice) => {
            setChoices((all) => ({ ...all, [path]: choice }));
          }}
          intro={
            <p>
              Your folder and version {version} have different files under these names. Files like
              these can’t be combined, so choose what to keep.
            </p>
          }
          explain={explain}
        />
      ) : (
        <Summary project={project} comparison={comparison} />
      )}
    </Modal>
  );
}

function Summary({
  project,
  comparison,
}: {
  project: ProjectSummary;
  comparison: FolderComparison;
}) {
  const version = comparison.targetVersion;
  const conflicts = comparison.conflicts.length;
  const changesNothing = comparison.onlyShared.length === 0 && conflicts === 0;
  return (
    <>
      <p>
        Register read your folder “{project.name}” and compared it with version {version}. Nothing
        in it has changed yet.
      </p>
      {!comparison.inCommon && (
        <Notice tone="warn" icon={CircleAlert}>
          <strong>Nothing in this folder is part of the shared version.</strong> If it’s a different
          project that happens to have the same name, cancel, rename the folder, and download the
          shared version instead.
        </Notice>
      )}
      <dl className="facts comparison">
        <Tile label="The same" files={comparison.same} />
        <Tile label="Only in the shared version" files={comparison.onlyShared} note="Added" />
        <Tile label="Only in your folder" files={comparison.onlyHere} note="Stay as they are" />
        <Tile
          label="Different"
          files={comparison.conflicts}
          note={conflicts > 0 ? "You choose" : undefined}
        />
      </dl>
      {comparison.onlyShared.length > 0 && (
        <section className="preview-section">
          <h3>Added to your folder</h3>
          <FileList
            changes={comparison.onlyShared
              .slice(0, LISTED)
              .map((file) => ({ ...file, kind: "added" as const }))}
          />
          <More files={comparison.onlyShared} />
        </section>
      )}
      {comparison.onlyHere.length > 0 && (
        <section className="preview-section">
          <h3>Only in your folder</h3>
          <p className="muted small">
            These stay as they are and show as your changes, which you can share later.
          </p>
          <Paths files={comparison.onlyHere} />
        </section>
      )}
      {conflicts > 0 && (
        <Notice tone="warn" icon={CircleAlert}>
          <strong>
            {plural(conflicts, "file")} {conflicts === 1 ? "is" : "are"} different in your folder.
          </strong>{" "}
          You’ll choose what to keep next. Unless you choose otherwise, you keep both: the shared
          file takes the name and yours stays next to it.
        </Notice>
      )}
      {comparison.profile === "ableton-live" && conflicts > 0 && (
        <Notice tone="info" icon={Music}>
          Live Sets change every time they’re saved, so a set is usually different even when the
          music is the same. Keeping both leaves two sets side by side: open them in Live and remove
          the one you don’t need.
        </Notice>
      )}
      {changesNothing && (
        <Notice tone="info" icon={CircleCheck}>
          Nothing in your folder needs to change.
        </Notice>
      )}
      <p className="muted small">
        {comparison.downloadBytes > 0 &&
          `${formatSize(comparison.downloadBytes)} to download; what’s already in your folder is copied. `}
        Afterwards the project is on this computer at version {version}, and what’s only yours shows
        under Your changes.
      </p>
    </>
  );
}

function Tile({
  label,
  files,
  note,
}: {
  label: string;
  files: (ComparedFile | Conflict)[];
  note?: string;
}) {
  return (
    <div className="fact">
      <dt className="eyebrow">{label}</dt>
      <dd>
        <span className="fact-value">{plural(files.length, "file")}</span>
        {note && files.length > 0 && <span className="fact-note">{note}</span>}
      </dd>
    </div>
  );
}

function Paths({ files }: { files: ComparedFile[] }) {
  return (
    <>
      <PathList paths={files.slice(0, LISTED).map((file) => file.path)} />
      <More files={files} />
    </>
  );
}

function More({ files }: { files: ComparedFile[] }) {
  if (files.length <= LISTED) return null;
  return <p className="muted small">and {plural(files.length - LISTED, "more file")}</p>;
}

function explain(conflict: Conflict): string {
  return `Your copy and ${conflict.theirs.name}’s shared one have different content.`;
}
