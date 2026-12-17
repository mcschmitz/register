import { Archive, CircleAlert, CircleCheck, RefreshCw } from "lucide-react";
import { useTasks } from "../app/tasks";
import { useState, type ReactNode } from "react";
import { useEngine, useLive } from "../engine/context";
import type {
  ChangePreview,
  Conflict,
  ConflictChoice,
  ProjectSummary,
} from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { formatClock, formatSize, plural, splitPath } from "../format";
import { FileList, Modal, Notice, PathList, Skeleton, errorMessage } from "../ui/ui";

export function UpdateDialog({
  register,
  project,
  onClose,
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  onClose: () => void;
}) {
  const engine = useEngine();
  // Loaded once: a version shared while the dialog is open is not applied unseen.
  const preview = useLive(
    (e) => e.previewUpdate(register.id, project.id, {}),
    `update:${project.id}`,
  );
  const tasks = useTasks();
  const [step, setStep] = useState<"preview" | "conflicts">("preview");
  const [choices, setChoices] = useState<Record<string, ConflictChoice>>({});

  const ready = preview.state === "ready" ? preview.data : null;

  const getLatest = () => {
    if (!ready) return;
    const to = ready.targetVersion;
    tasks.start(
      project.id,
      "update",
      (onProgress) => engine.update(register.id, project.id, to, choices, onProgress),
      {
        done: (applied) =>
          `${project.name} now matches version ${applied.version}.` +
          (applied.backup ? " Your replaced changes are in Backups." : ""),
        failed: (error) => `Couldn’t get the latest ${project.name}. ${errorMessage(error)}`,
      },
    );
    onClose();
  };

  const needsDecision = ready && ready.conflicts.length > 0 && step === "preview";
  const confirmLabel = `Get version ${ready?.targetVersion ?? ""}`;

  return (
    <Modal
      title={
        step === "conflicts"
          ? `${plural(ready?.conflicts.length ?? 0, "file")} changed on both sides`
          : `What changes in ${project.name}`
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
                setStep("preview");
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
            <button
              type="button"
              className="button button-primary"
              disabled={!ready}
              onClick={getLatest}
            >
              <RefreshCw aria-hidden size={18} />
              {confirmLabel}
            </button>
          )}
        </>
      }
    >
      {!ready ? (
        <Skeleton lines={4} />
      ) : step === "conflicts" ? (
        <ConflictChoices
          conflicts={ready.conflicts}
          choices={choices}
          onChange={(path, choice) => {
            setChoices((all) => ({ ...all, [path]: choice }));
          }}
        />
      ) : (
        <UpdateSummary preview={ready} />
      )}
    </Modal>
  );
}

function UpdateSummary({ preview }: { preview: ChangePreview }) {
  const conflicted = new Set(preview.conflicts.map((c) => c.path));
  const incoming = preview.changes.filter((c) => !conflicted.has(c.path));
  const backups = preview.backedUp.filter((path) => !conflicted.has(path));
  return (
    <>
      <p>
        Your folder will match <strong>version {preview.targetVersion}</strong>.{" "}
        {preview.downloadBytes > 0 && (
          <span className="muted">{formatSize(preview.downloadBytes)} to download.</span>
        )}
      </p>
      {incoming.length > 0 && (
        <section className="preview-section">
          <h3>Coming in</h3>
          <FileList changes={incoming} />
        </section>
      )}
      {preview.keptLocal.length > 0 && (
        <section className="preview-section">
          <h3>Your changes that stay</h3>
          <p className="muted small">Nobody else changed these, so your version stays.</p>
          <PathList paths={preview.keptLocal} />
        </section>
      )}
      {backups.length > 0 && (
        <Notice tone="info" icon={Archive}>
          Your unshared changes to {plural(backups.length, "file")} are put aside before they are
          replaced. You’ll find them under Backups in the project list.
        </Notice>
      )}
      {preview.conflicts.length > 0 && (
        <Notice tone="warn" icon={CircleAlert}>
          <strong>
            {plural(preview.conflicts.length, "file")} changed both by you and by{" "}
            {names(preview.conflicts)}.
          </strong>{" "}
          You’ll choose what to keep next.
        </Notice>
      )}
      {incoming.length > 0 && backups.length === 0 && (
        <p className="muted small">
          Files that are replaced or removed stay in the version history.
        </p>
      )}
      {incoming.length === 0 && preview.conflicts.length === 0 && (
        <Notice tone="info" icon={CircleCheck}>
          Nothing in your folder needs to change.
        </Notice>
      )}
    </>
  );
}

function names(conflicts: Conflict[]) {
  const unique = [...new Set(conflicts.map((c) => c.theirs.name))];
  return new Intl.ListFormat(undefined, { type: "conjunction" }).format(unique);
}

/** How the other side's file is named in a sentence, such as "Alex’s version". */
export interface TheirSide {
  file: (conflict: Conflict) => string;
  /** The same, where "version" was just said. */
  short: (conflict: Conflict) => string;
  choice: (conflict: Conflict) => string;
}

const sharedBy: TheirSide = {
  file: (conflict) => `${conflict.theirs.name}’s version`,
  short: (conflict) => `${conflict.theirs.name}’s`,
  choice: (conflict) => `Use ${conflict.theirs.name}’s`,
};

function choiceText(
  choice: ConflictChoice,
  conflict: Conflict,
  file: string,
  side: TheirSide,
): string {
  const theirs = side.file(conflict);
  const copy = conflict.copy ? splitPath(conflict.copy)[0] : null;
  if (conflict.mineModifiedAt === null) {
    return choice === "keep-mine"
      ? `“${file}” stays removed on this computer.`
      : `${theirs} comes back as “${file}”.`;
  }
  if (conflict.theirsSizeBytes === null) {
    return choice === "take-theirs"
      ? `“${file}” is removed. Your version goes to Backups.`
      : `Your version keeps the name “${file}”.`;
  }
  switch (choice) {
    case "keep-both":
      return `${theirs} takes the name “${file}”. Yours stays next to it${copy ? ` as “${copy}”` : ""}.`;
    case "keep-mine":
      return `Your version stays. ${side.short(conflict)} is still in the version history.`;
    case "take-theirs":
      return `${theirs} replaces yours. Yours is put aside under Backups.`;
  }
}

function whatHappened(conflict: Conflict): string {
  const theirs = conflict.theirs.name;
  if (conflict.mineModifiedAt === null) return `You removed it; ${theirs} shared a change to it.`;
  const mine = `You changed it at ${formatClock(conflict.mineModifiedAt)}`;
  if (conflict.theirsSizeBytes === null) return `${mine}; ${theirs} removed it.`;
  return `${mine}; ${theirs} shared a different change.`;
}

/** One choice per file that differs on both sides; "keep-both" when there is none. */
export function ConflictChoices({
  conflicts,
  choices,
  onChange,
  intro,
  explain = whatHappened,
  side = sharedBy,
}: {
  conflicts: Conflict[];
  choices: Record<string, ConflictChoice>;
  onChange: (path: string, choice: ConflictChoice) => void;
  intro?: ReactNode;
  explain?: (conflict: Conflict) => string;
  side?: TheirSide;
}) {
  return (
    <>
      {intro ?? (
        <p>
          You and {names(conflicts)} both changed{" "}
          {conflicts.length === 1 ? "this file" : "these files"}. Files like these can’t be
          combined, so choose what to keep.
        </p>
      )}
      {conflicts.map((conflict) => {
        const [name, folder] = splitPath(conflict.path);
        const selected = choices[conflict.path] ?? "keep-both";
        const options: [ConflictChoice, string][] = [
          ["keep-both", "Keep both"],
          ["keep-mine", "Keep mine"],
          ["take-theirs", side.choice(conflict)],
        ];
        return (
          <fieldset key={conflict.path} className="conflict">
            <legend>
              <span className="conflict-file">{name}</span>
              {folder && <span className="muted small"> in {folder}</span>}
            </legend>
            <p className="muted small">{explain(conflict)}</p>
            <div className="choice-list">
              {options.map(([value, label]) => (
                <label key={value} className={selected === value ? "option selected" : "option"}>
                  <input
                    type="radio"
                    name={`conflict-${conflict.path}`}
                    value={value}
                    checked={selected === value}
                    onChange={() => {
                      onChange(conflict.path, value);
                    }}
                  />
                  <span>
                    <strong>
                      {label}
                      {value === "keep-both" && <span className="muted"> (safest)</span>}
                    </strong>
                    <span className="muted small">{choiceText(value, conflict, name, side)}</span>
                  </span>
                </label>
              ))}
            </div>
          </fieldset>
        );
      })}
      {conflicts.some((c) => c.mineModifiedAt !== null && choices[c.path] === "take-theirs") && (
        <p className="muted small">
          You can find your replaced version under Backups in the project list later.
        </p>
      )}
    </>
  );
}
