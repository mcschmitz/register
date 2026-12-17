import { CircleAlert, CircleCheck, FolderCheck, Music } from "lucide-react";
import { useState } from "react";
import { useTasks } from "../app/tasks";
import { useEngine } from "../engine/context";
import type {
  AbsentFiles,
  Applied,
  ComparedFile,
  Conflict,
  ConflictChoice,
  FolderComparison,
  ProjectSummary,
} from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { formatSize, plural } from "../format";
import { FileList, Modal, Notice, PathList, errorMessage, folderNameOf } from "../ui/ui";
import { ConflictChoices, type TheirSide } from "./UpdateDialog";

const LISTED = 30;

type Step = "summary" | "conflicts";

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
  const startUsing = useStartUsing(register, project, comparison);
  const [step, setStep] = useState<Step>("summary");
  const [choices, setChoices] = useState<Record<string, ConflictChoice>>({});
  const [absent, setAbsent] = useState<AbsentFiles | null>(null);
  const returned = comparison.folderReturned;
  const allMine =
    returned &&
    comparison.conflicts.length > 0 &&
    comparison.conflicts.every((conflict) => choices[conflict.path] === "keep-mine");
  const needsDecision = comparison.conflicts.length > 0 && step === "summary" && !allMine;
  const unanswered = returned && comparison.onlyShared.length > 0 && absent === null;

  return (
    <Modal
      title={titleOf(step, comparison)}
      onClose={onClose}
      wide
      footer={
        <CompareFooter
          step={step}
          needsDecision={needsDecision}
          unanswered={unanswered}
          inCommon={comparison.inCommon}
          onStep={setStep}
          onClose={onClose}
          onUse={() => {
            startUsing(choices, absent);
            onClose();
          }}
        />
      }
    >
      {step === "conflicts" ? (
        <ConflictsStep
          comparison={comparison}
          choices={choices}
          onChange={(path, choice) => {
            setChoices((all) => ({ ...all, [path]: choice }));
          }}
        />
      ) : (
        <Summary
          project={project}
          comparison={comparison}
          absent={absent}
          onAbsent={setAbsent}
          allMine={allMine}
          onAllMine={() => {
            setChoices(
              Object.fromEntries(
                comparison.conflicts.map((conflict) => [conflict.path, "keep-mine" as const]),
              ),
            );
          }}
          onPerFile={() => {
            setStep("conflicts");
          }}
        />
      )}
    </Modal>
  );
}

/** Starts using the compared folder; it carries on after the dialog closes. */
function useStartUsing(
  register: RegisterInfo,
  project: ProjectSummary,
  comparison: FolderComparison,
) {
  const engine = useEngine();
  const tasks = useTasks();
  const renamed = comparison.folderReturned && comparison.folder !== folderNameOf(project);
  return (choices: Record<string, ConflictChoice>, absent: AbsentFiles | null) => {
    tasks.start(
      project.id,
      "use-folder",
      (onProgress) =>
        engine.useFolder(
          register.id,
          project.id,
          comparison.targetVersion,
          comparison.shown,
          choices,
          absent && {
            choice: absent,
            files: comparison.onlyShared.map((file) => file.path),
          },
          renamed ? comparison.folder : null,
          onProgress,
        ),
      {
        done: (applied) => usedMessage(project, comparison, renamed, applied),
        failed: (error) => `Couldn’t use your ${project.name} folder. ${errorMessage(error)}`,
      },
    );
  };
}

function titleOf(step: Step, comparison: FolderComparison): string {
  return step === "conflicts"
    ? `${plural(comparison.conflicts.length, "file")} different`
    : `Your folder and version ${comparison.targetVersion}`;
}

function ConflictsStep({
  comparison,
  choices,
  onChange,
}: {
  comparison: FolderComparison;
  choices: Record<string, ConflictChoice>;
  onChange: (path: string, choice: ConflictChoice) => void;
}) {
  const version = comparison.targetVersion;
  const returned = comparison.folderReturned;
  return (
    <ConflictChoices
      conflicts={comparison.conflicts}
      choices={choices}
      onChange={onChange}
      intro={
        <p>
          Your folder and version {version} have different files under these names. Files like these
          can’t be combined, so choose what to keep.
        </p>
      }
      explain={returned ? explainReturned : explain}
      side={returned ? versionSide(version) : undefined}
    />
  );
}

function usedMessage(
  project: ProjectSummary,
  comparison: FolderComparison,
  renamed: boolean,
  applied: Applied,
): string {
  const where = renamed
    ? `${project.name} uses the folder “${comparison.folder}” on this computer now, at version ${applied.version}.`
    : comparison.folderReturned
      ? `${project.name} uses its folder again, at version ${applied.version}.`
      : `${project.name} is on this computer at version ${applied.version}.`;
  return (
    where +
    ` Your own files are under Your changes.` +
    (applied.backup ? " The files you replaced are in Backups." : "")
  );
}

function CompareFooter({
  step,
  needsDecision,
  unanswered,
  inCommon,
  onStep,
  onClose,
  onUse,
}: {
  step: Step;
  needsDecision: boolean;
  unanswered: boolean;
  inCommon: boolean;
  onStep: (step: Step) => void;
  onClose: () => void;
  onUse: () => void;
}) {
  return (
    <>
      {step === "conflicts" ? (
        <button
          type="button"
          className="button"
          onClick={() => {
            onStep("summary");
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
          disabled={unanswered}
          onClick={() => {
            onStep("conflicts");
          }}
        >
          Next: choose what to keep
        </button>
      ) : (
        <button
          type="button"
          className="button button-primary"
          disabled={unanswered}
          onClick={onUse}
        >
          <FolderCheck aria-hidden size={18} />
          {inCommon ? "Use this folder" : "Use this folder anyway"}
        </button>
      )}
    </>
  );
}

function Summary({
  project,
  comparison,
  absent,
  onAbsent,
  allMine,
  onAllMine,
  onPerFile,
}: {
  project: ProjectSummary;
  comparison: FolderComparison;
  absent: AbsentFiles | null;
  onAbsent: (absent: AbsentFiles) => void;
  allMine: boolean;
  onAllMine: () => void;
  onPerFile: () => void;
}) {
  const version = comparison.targetVersion;
  const returned = comparison.folderReturned;
  const conflicts = comparison.conflicts.length;
  const changesNothing = comparison.onlyShared.length === 0 && conflicts === 0;
  return (
    <>
      <ComparisonIntro project={project} comparison={comparison} />
      <dl className="facts comparison">
        <Tile label="The same" files={comparison.same} />
        {returned ? (
          <Tile label="Missing from your folder" files={comparison.onlyShared} note="You choose" />
        ) : (
          <Tile label="Only in the shared version" files={comparison.onlyShared} note="Added" />
        )}
        <Tile label="Only in your folder" files={comparison.onlyHere} note="Stay as they are" />
        <Tile
          label="Different"
          files={comparison.conflicts}
          note={conflicts > 0 ? "You choose" : undefined}
        />
      </dl>
      {returned && comparison.onlyShared.length > 0 && (
        <Absent
          version={version}
          files={comparison.onlyShared}
          absent={absent}
          onAbsent={onAbsent}
        />
      )}
      {!returned && comparison.onlyShared.length > 0 && (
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
        <ConflictNotice
          comparison={comparison}
          allMine={allMine}
          onAllMine={onAllMine}
          onPerFile={onPerFile}
        />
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
          `${returned ? "Up to " : ""}${formatSize(comparison.downloadBytes)} to download; what’s already in your folder is copied. `}
        Afterwards the project is on this computer at version {version}, and what’s only yours shows
        under Your changes.
      </p>
    </>
  );
}

function ComparisonIntro({
  project,
  comparison,
}: {
  project: ProjectSummary;
  comparison: FolderComparison;
}) {
  const { targetVersion: version, folderReturned: returned } = comparison;
  const folder = comparison.folder;
  const renamed = returned && folder !== folderNameOf(project);
  return (
    <>
      {renamed ? (
        <p>
          Register read the folder “{folder}” and compared it with version {version}, the version
          you had. Nothing in it has changed yet. Using it makes it this project’s folder on this
          computer; everyone else still sees the project as “{project.name}”.
        </p>
      ) : returned ? (
        <p>
          Your folder “{folder}” is back, but it isn’t what this computer had. Register read it and
          compared it with version {version}, the version you had. Nothing in it has changed yet.
        </p>
      ) : (
        <p>
          Register read your folder “{project.name}” and compared it with version {version}. Nothing
          in it has changed yet.
        </p>
      )}
      {!comparison.inCommon && (
        <Notice tone="warn" icon={CircleAlert}>
          {returned ? (
            <>
              <strong>Nothing in this folder is part of version {version}.</strong> If it’s a
              different project, cancel and rename the folder; then the project shows its folder as
              missing again.
            </>
          ) : (
            <>
              <strong>Nothing in this folder is part of the shared version.</strong> If it’s a
              different project that happens to have the same name, cancel, rename the folder, and
              download the shared version instead.
            </>
          )}
        </Notice>
      )}
    </>
  );
}

function ConflictNotice({
  comparison,
  allMine,
  onAllMine,
  onPerFile,
}: {
  comparison: FolderComparison;
  allMine: boolean;
  onAllMine: () => void;
  onPerFile: () => void;
}) {
  const conflicts = comparison.conflicts.length;
  const version = comparison.targetVersion;
  if (!comparison.folderReturned)
    return (
      <Notice tone="warn" icon={CircleAlert}>
        <strong>
          {plural(conflicts, "file")} {conflicts === 1 ? "is" : "are"} different in your folder.
        </strong>{" "}
        You’ll choose what to keep next. Unless you choose otherwise, you keep both: the shared file
        takes the name and yours stays next to it.
      </Notice>
    );
  if (allMine)
    return (
      <Notice tone="info" icon={CircleCheck}>
        <p>
          <strong>
            You keep your version of {conflicts === 1 ? "the file" : `all ${conflicts}`}.
          </strong>{" "}
          {conflicts === 1 ? "It shows" : "They show"} under Your changes.
        </p>
        <div className="button-row">
          <button type="button" className="button button-quiet button-small" onClick={onPerFile}>
            Choose per file instead
          </button>
        </div>
      </Notice>
    );
  return (
    <Notice tone="warn" icon={CircleAlert}>
      <p>
        <strong>
          {plural(conflicts, "file")} {conflicts === 1 ? "is" : "are"} different in your folder.
        </strong>{" "}
        If this is your own folder with more work in it, keep yours. Otherwise choose per file next;
        unless you choose otherwise, you keep both: the file from version {version} takes the name
        and yours stays next to it.
      </p>
      <div className="button-row">
        <button type="button" className="button button-small" onClick={onAllMine}>
          Keep mine for {conflicts === 1 ? "it" : `all ${conflicts}`}
        </button>
      </div>
    </Notice>
  );
}

function Absent({
  version,
  files,
  absent,
  onAbsent,
}: {
  version: number;
  files: ComparedFile[];
  absent: AbsentFiles | null;
  onAbsent: (absent: AbsentFiles) => void;
}) {
  const one = files.length === 1;
  const options: [AbsentFiles, string, string][] = [
    [
      "bring-back",
      `Bring ${one ? "it" : "them"} back from version ${version}`,
      `${one ? "It’s" : "They’re"} put back into your folder.`,
    ],
    [
      "keep-removed",
      `I removed ${one ? "it" : "them"} on purpose`,
      `${one ? "It stays" : "They stay"} out of your folder and ${one ? "shows" : "show"} under ` +
        `Your changes. Sharing then removes ${one ? "it" : "them"} for everyone.`,
    ],
  ];
  return (
    <section className="preview-section">
      <h3>Missing from your folder</h3>
      <p className="muted small">
        Version {version} has {one ? "this file" : "these files"}, your folder doesn’t.
      </p>
      <Paths files={files} />
      <fieldset className="conflict">
        <legend>What should happen to {one ? "it" : "them"}?</legend>
        <div className="choice-list">
          {options.map(([value, label, text]) => (
            <label key={value} className={absent === value ? "option selected" : "option"}>
              <input
                type="radio"
                name="absent-files"
                value={value}
                checked={absent === value}
                onChange={() => {
                  onAbsent(value);
                }}
              />
              <span>
                <strong>{label}</strong>
                <span className="muted small">{text}</span>
              </span>
            </label>
          ))}
        </div>
        {absent === null && <p className="muted small">Choose one to go on.</p>}
      </fieldset>
    </section>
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

function explainReturned(): string {
  return "Your folder has this file with other content than the version you had.";
}

function versionSide(version: number): TheirSide {
  return {
    file: () => `The file from version ${version}`,
    short: () => `The file from version ${version}`,
    choice: () => `Use version ${version}’s`,
  };
}
