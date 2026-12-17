import { CircleAlert, Folder, FolderOpen, FolderSearch, Send } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { useTasks } from "../app/tasks";
import { useEngine, useLive, type Live } from "../engine/context";
import type { AddingProject, LiveSetInfo, NewFolder, SharePreview } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { fileManagerName, formatSize, plural } from "../format";
import { Modal, Notice, Skeleton, errorMessage } from "../ui/ui";
import { ProblemList } from "./ProblemList";
import { ProfileNotes } from "./ProfileNotes";

export function AddProjectDialog({
  register,
  onClose,
  onStarted,
  onUseFor,
}: {
  register: RegisterInfo;
  onClose: () => void;
  /** The folder holds the files of a project whose folder is missing, and becomes its folder. */
  onUseFor: (project: string, folder: string) => void;
  /** The folders that are now being added, in the order they were listed. */
  onStarted: (started: AddingProject[]) => void;
}) {
  const folders = useLive((e) => e.listNewFolders(register.id), `new-folders:${register.id}`);
  const picks = useFolderPicks(register.id, folders.state === "ready" ? folders.data : []);
  const [message, setMessage] = useState("First version");
  const { ticked, shareable, leftOut } = picks;
  const { starting, error, share } = useShare(register.id, (started) => {
    onStarted(started);
    onClose();
  });

  return (
    <Modal
      title="Add projects"
      onClose={onClose}
      busy={starting}
      wide
      footer={
        <>
          <button type="button" className="button" onClick={onClose} disabled={starting}>
            Cancel
          </button>
          <button
            type="submit"
            form="add-form"
            className="button button-primary"
            disabled={shareable.length === 0 || picks.checking || starting || !message.trim()}
          >
            <Send aria-hidden size={18} />
            Share {plural(shareable.length, "project")}
          </button>
        </>
      }
    >
      <form
        id="add-form"
        onSubmit={(event) => {
          event.preventDefault();
          void share(shareable, message.trim());
        }}
      >
        <p>
          Projects are folders inside <span className="path">{register.folder}</span>. Choose the
          ones to share with everyone in {register.name}. Each becomes a project of its own.
        </p>
        <Folders folders={folders} picks={picks} starting={starting} onUseFor={onUseFor} />
        {leftOut > 0 && (
          <p className="muted small">
            {leftOut === 1 ? "One folder is" : `${leftOut} folders are`} left out until their files
            are sorted out. The others are shared.
          </p>
        )}
        {ticked.length > 0 && (
          <FirstNote
            message={message}
            onChange={setMessage}
            disabled={starting}
            several={ticked.length > 1}
          />
        )}
        {error !== null && (
          <Notice tone="problem" icon={CircleAlert}>
            {errorMessage(error)}
          </Notice>
        )}
      </form>
    </Modal>
  );
}

/** Starts adding folders; those refused are told about, and only if none started is the
 * dialog's error set. */
function useShare(registerId: string, onStarted: (started: AddingProject[]) => void) {
  const engine = useEngine();
  const tasks = useTasks();
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const share = async (folders: NewFolder[], message: string) => {
    setStarting(true);
    setError(null);
    const started: AddingProject[] = [];
    const refused: [string, unknown][] = [];
    for (const folder of folders) {
      try {
        started.push(await engine.startAdd(registerId, folder.name, message));
      } catch (failure) {
        refused.push([folder.name, failure]);
      }
    }
    if (started.length === 0) {
      setStarting(false);
      setError(refused[0]?.[1] ?? null);
      return;
    }
    for (const [name, failure] of refused) {
      tasks.notify(`Couldn’t add ${name}. ${errorMessage(failure)}`, "problem");
    }
    onStarted(started);
  };

  return { starting, error, share };
}

/** The folders chosen to share, each checked as soon as it is chosen. */
function useFolderPicks(registerId: string, all: NewFolder[]) {
  const engine = useEngine();
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [checks, setChecks] = useState<Record<string, Live<SharePreview> | undefined>>({});

  const ticked = all.filter((folder) => chosen.has(folder.name));
  const checkOf = (folder: NewFolder) => checks[folder.name] ?? { state: "loading" };
  const shareable = ticked.filter((folder) => {
    const check = checkOf(folder);
    return check.state === "ready" && check.data.problems.length === 0;
  });
  const checking = ticked.some((folder) => checkOf(folder).state === "loading");
  const leftOut = ticked.filter((folder) => {
    const check = checkOf(folder);
    return check.state === "error" || (check.state === "ready" && check.data.problems.length > 0);
  }).length;

  const choose = (names: string[], on: boolean) => {
    setChosen((current) => {
      const next = new Set(current);
      for (const name of names) {
        if (on) next.add(name);
        else next.delete(name);
      }
      return next;
    });
    for (const name of on ? names : []) {
      if (checks[name]) continue;
      setChecks((current) => ({ ...current, [name]: { state: "loading" } }));
      engine.previewAddProject(registerId, name).then(
        (data) => {
          setChecks((current) => ({ ...current, [name]: { state: "ready", data } }));
        },
        (failure: unknown) => {
          setChecks((current) => ({ ...current, [name]: { state: "error", error: failure } }));
        },
      );
    }
  };

  return { chosen, ticked, checkOf, shareable, checking, leftOut, choose };
}

function Folders({
  folders,
  picks,
  starting,
  onUseFor,
}: {
  folders: Live<NewFolder[]>;
  picks: ReturnType<typeof useFolderPicks>;
  starting: boolean;
  onUseFor: (project: string, folder: string) => void;
}) {
  if (folders.state !== "ready") return <Skeleton lines={2} />;
  const all = folders.data;
  if (all.length === 0) {
    return (
      <Notice tone="info" icon={FolderOpen}>
        Every folder there is already shared. Move or copy a project folder into it in{" "}
        {fileManagerName}, and it shows up here.
      </Notice>
    );
  }
  const { chosen, choose } = picks;
  return (
    <fieldset className="choice-list" disabled={starting}>
      <legend className="field-label">Folders</legend>
      {all.length > 1 && (
        <ChooseAll
          count={all.length}
          chosen={picks.ticked.length}
          onChange={(on) => {
            choose(
              all.map((folder) => folder.name),
              on,
            );
          }}
        />
      )}
      {all.map((folder) => (
        <FolderChoice
          key={folder.name}
          folder={folder}
          chosen={chosen.has(folder.name)}
          check={chosen.has(folder.name) ? picks.checkOf(folder) : undefined}
          onChange={(on) => {
            choose([folder.name], on);
          }}
          onUseFor={onUseFor}
        />
      ))}
    </fieldset>
  );
}

function FirstNote({
  message,
  onChange,
  disabled,
  several,
}: {
  message: string;
  onChange: (message: string) => void;
  disabled: boolean;
  several: boolean;
}) {
  const id = useId();
  return (
    <div className="field">
      <label className="field-label" htmlFor={id}>
        A note for the first version
      </label>
      <input
        id={id}
        type="text"
        value={message}
        disabled={disabled}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
      {several && <span className="muted small">The same note goes with each project.</span>}
    </div>
  );
}

function ChooseAll({
  count,
  chosen,
  onChange,
}: {
  count: number;
  chosen: number;
  onChange: (on: boolean) => void;
}) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (ref.current) ref.current.indeterminate = chosen > 0 && chosen < count;
  }, [chosen, count]);
  return (
    <label className="option">
      <input
        ref={ref}
        type="checkbox"
        checked={chosen === count}
        onChange={(event) => {
          onChange(event.target.checked);
        }}
      />
      <span>
        <strong>All {count} folders</strong>
      </span>
    </label>
  );
}

function FolderChoice({
  folder,
  chosen,
  check,
  onChange,
  onUseFor,
}: {
  folder: NewFolder;
  chosen: boolean;
  check?: Live<SharePreview>;
  onChange: (on: boolean) => void;
  onUseFor: (project: string, folder: string) => void;
}) {
  const ready = check?.state === "ready" ? check.data : null;
  const blocked = Boolean(ready && ready.problems.length > 0);
  const live = ready ? newestLive(ready.liveSets) : null;
  const size =
    `${plural(folder.fileCount, "file")} · ${formatSize(folder.sizeBytes)}` +
    (live ? ` · Saved with Live ${live}` : "");
  const state =
    check?.state === "loading"
      ? " · Checking its files…"
      : check?.state === "error"
        ? ` · Can’t be checked: ${errorMessage(check.error)}`
        : blocked
          ? " · Left out: some files need attention"
          : "";
  return (
    <>
      <label className={chosen ? "option selected" : "option"}>
        <input
          type="checkbox"
          checked={chosen}
          onChange={(event) => {
            onChange(event.target.checked);
          }}
        />
        <Folder aria-hidden size={18} />
        <span>
          <strong>{folder.name}</strong>
          <span className="muted small">
            {size}
            {state}
          </span>
        </span>
      </label>
      {folder.missingProject && (
        <Notice tone="warn" icon={FolderSearch}>
          <p>
            This looks like the folder of “{folder.missingProject}”, which is missing from the
            register folder: it has all of that project’s files. To keep it as that project, use it
            for “{folder.missingProject}” instead of adding it. Adding it shares the files a second
            time, as a new project.
          </p>
          {folder.missingProjectId && (
            <div className="button-row">
              <button
                type="button"
                className="button button-small"
                onClick={() => {
                  if (folder.missingProjectId) onUseFor(folder.missingProjectId, folder.name);
                }}
              >
                Use it for “{folder.missingProject}”
              </button>
            </div>
          )}
        </Notice>
      )}
      {ready && blocked && <ProblemList problems={ready.problems} />}
      {ready && !blocked && <ProfileNotes warnings={ready.warnings} liveSets={[]} />}
    </>
  );
}

/** Members with an older Live cannot open the folder's newest set. */
function newestLive(sets: LiveSetInfo[]): string | null {
  const versions = sets.flatMap((set) => (set.savedWith ? [set.savedWith] : []));
  versions.sort((a, b) => b.major - a.major || b.minor - a.minor || b.patch - a.patch);
  const newest = versions[0];
  return newest ? `${newest.major}.${newest.minor}.${newest.patch}` : null;
}
