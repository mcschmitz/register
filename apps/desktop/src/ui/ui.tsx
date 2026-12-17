import {
  ArrowDownToLine,
  ArrowUpFromLine,
  CircleAlert,
  CircleCheck,
  CirclePause,
  Clock,
  FilePen,
  FileMinus,
  FilePlus,
  FolderSearch,
  FolderX,
  Sparkles,
  Trash2,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useId, useRef, type ReactNode } from "react";
import type { Member } from "../engine/memberTypes";
import type { FileChange, ProjectStatus, ProjectSummary, Progress } from "../engine/projectTypes";
import { describeTimeLeft } from "../app/timeLeft";
import type { StorageWords } from "../format";
import { formatSize, plural, splitPath } from "../format";

export function Modal({
  title,
  onClose,
  children,
  footer,
  busy = false,
  wide = false,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  /** Blocks closing while something runs. */
  busy?: boolean;
  wide?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  useEffect(() => {
    const dialog = ref.current;
    const opener = document.activeElement;
    if (dialog && !dialog.open) {
      dialog.showModal();
      dialog.focus();
    }
    return () => {
      dialog?.close();
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, []);

  return (
    <dialog
      ref={ref}
      className={wide ? "modal modal-wide" : "modal"}
      tabIndex={-1}
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
    >
      <header className="modal-header">
        <h2 id={titleId}>{title}</h2>
        <button
          type="button"
          className="icon-button"
          aria-label="Close"
          onClick={onClose}
          disabled={busy}
        >
          <X aria-hidden size={18} />
        </button>
      </header>
      <div className="modal-body">{children}</div>
      {footer && <footer className="modal-footer">{footer}</footer>}
    </dialog>
  );
}

export const statusText: Record<ProjectStatus, string> = {
  "not-downloaded": "Not downloaded",
  "up-to-date": "Up to date",
  "local-changes": "Your changes",
  "update-available": "New version",
  "local-changes-and-update": "New version + your changes",
  "in-trash": "In the trash",
  "folder-unavailable": "Folder unavailable",
  "folder-missing": "Folder missing",
  "folder-returned": "Folder is back",
};

const statusIcons: Record<ProjectStatus, LucideIcon[]> = {
  "not-downloaded": [ArrowDownToLine],
  "up-to-date": [CircleCheck],
  "local-changes": [FilePen],
  "update-available": [Sparkles],
  "local-changes-and-update": [Sparkles, FilePen],
  "in-trash": [Trash2],
  "folder-unavailable": [FolderX],
  "folder-missing": [FolderSearch],
  "folder-returned": [FolderSearch],
};

/** Where a folder being shared for the first time is. */
export type AddingStatus = "sharing-first" | "waiting-turn" | "add-stopped" | "add-failed";

export const addingText: Record<AddingStatus, string> = {
  "sharing-first": "Sharing for the first time",
  "waiting-turn": "Waiting its turn",
  "add-stopped": "Not finished",
  "add-failed": "Couldn’t share it",
};

const addingIcons: Record<AddingStatus, LucideIcon[]> = {
  "sharing-first": [ArrowUpFromLine],
  "waiting-turn": [Clock],
  "add-stopped": [CirclePause],
  "add-failed": [CircleAlert],
};

/** Small coloured symbol; the words next to it say the same. */
export function StatusSymbol({ status }: { status: ProjectStatus | AddingStatus }) {
  const icons =
    status in addingIcons
      ? addingIcons[status as AddingStatus]
      : statusIcons[status as ProjectStatus];
  return (
    <span className={`signal signal-${status}`} aria-hidden>
      {icons.map((Icon, index) => (
        <Icon key={index} size={icons.length > 1 ? 13 : 17} strokeWidth={2} />
      ))}
    </span>
  );
}

const phaseText: Record<Progress["phase"], string> = {
  waiting: "Waiting its turn",
  preparing: "Getting ready",
  reading: "Reading your folder",
  uploading: "Sending",
  downloading: "Downloading",
  finishing: "Finishing up",
};

export function ProgressBar({
  progress,
  label,
  secondsLeft,
  showLeft = false,
}: {
  progress?: Progress;
  label: string;
  secondsLeft?: number;
  /** Also says how much is left and, once known, about how long it takes. */
  showLeft?: boolean;
}) {
  const fraction =
    progress && progress.totalBytes > 0 ? progress.doneBytes / progress.totalBytes : undefined;
  const transferring =
    progress &&
    (progress.phase === "reading" ||
      progress.phase === "uploading" ||
      progress.phase === "downloading");
  const detail = transferring
    ? `${formatSize(progress.doneBytes)} of ${formatSize(progress.totalBytes)} · ${progress.doneFiles} of ${plural(progress.totalFiles, "file")}`
    : undefined;
  return (
    <div className="progress">
      <div className="progress-text">
        <span>{progress ? phaseText[progress.phase] : label}</span>
        {detail && <span className="muted">{detail}</span>}
      </div>
      <div
        className="progress-track"
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={fraction === undefined ? undefined : Math.round(fraction * 100)}
      >
        <div
          className={fraction === undefined ? "progress-fill indeterminate" : "progress-fill"}
          style={{ width: fraction === undefined ? undefined : `${fraction * 100}%` }}
        />
      </div>
      {showLeft && transferring && (
        <p className="muted small">
          {formatSize(progress.totalBytes - progress.doneBytes)} to go
          {secondsLeft !== undefined && ` · ${describeTimeLeft(secondsLeft).toLowerCase()}`}
        </p>
      )}
    </div>
  );
}

const avatarHues = [18, 160, 210, 280, 330, 45, 100];

export function Avatar({ member, size = 28 }: { member: Member; size?: number }) {
  let hash = 0;
  for (const char of member.id) hash = (hash * 31 + char.charCodeAt(0)) | 0;
  const hue = avatarHues[Math.abs(hash) % avatarHues.length] ?? 0;
  return (
    <span
      className="avatar"
      aria-hidden
      style={{ width: size, height: size, fontSize: size * 0.42, "--hue": hue } as object}
    >
      {member.name.slice(0, 1).toUpperCase()}
    </span>
  );
}

const changeIcon = { added: FilePlus, changed: FilePen, removed: FileMinus };
const changeText = { added: "New", changed: "Changed", removed: "Removed" };

export function FileList({
  changes,
  note,
}: {
  changes: FileChange[];
  note?: (change: FileChange) => ReactNode;
}) {
  return (
    <ul className="file-list">
      {changes.map((change) => {
        const Icon = changeIcon[change.kind];
        const [name, folder] = splitPath(change.path);
        return (
          <li key={change.path} className={`file file-${change.kind}`}>
            <Icon aria-hidden size={16} />
            <span className="file-name">
              <span>{name}</span>
              {folder && <span className="muted file-folder">{folder}</span>}
            </span>
            <span className="file-kind">
              {note?.(change) ?? changeText[change.kind]}
              {change.kind !== "removed" && (
                <span className="muted"> · {formatSize(change.sizeBytes)}</span>
              )}
            </span>
          </li>
        );
      })}
    </ul>
  );
}

export function PathList({ paths }: { paths: string[] }) {
  return (
    <ul className="file-list">
      {paths.map((path) => {
        const [name, folder] = splitPath(path);
        return (
          <li key={path} className="file">
            <FilePen aria-hidden size={16} />
            <span className="file-name">
              <span>{name}</span>
              {folder && <span className="muted file-folder">{folder}</span>}
            </span>
          </li>
        );
      })}
    </ul>
  );
}

/** The storage's name is an identifier people compare, so it is shown letter for letter. */
export function StorageText({ words }: { words: StorageWords }) {
  return (
    <>
      {words.before}
      {words.name !== null && <span className="storage-name">{words.name}</span>}
      {words.after}
    </>
  );
}

export function Notice({
  tone,
  icon: Icon,
  children,
}: {
  tone: "info" | "warn" | "problem";
  icon: LucideIcon;
  children: ReactNode;
}) {
  return (
    <div className={`notice notice-${tone}`} role={tone === "problem" ? "alert" : undefined}>
      <Icon aria-hidden size={18} />
      <div>{children}</div>
    </div>
  );
}

export function Skeleton({ lines }: { lines: number }) {
  return (
    <div className="skeleton" role="status" aria-label="Loading">
      {Array.from({ length: lines }, (_, index) => (
        <div key={index} className="skeleton-line" />
      ))}
    </div>
  );
}

/** The project's folder name on this computer, or its name when it has no folder here. */
export function folderNameOf(project: { name: string; folder: string | null }): string {
  return project.folder?.split(/[\\/]/).filter(Boolean).at(-1) ?? project.name;
}

/** Where the project's folder on this computer is named differently from the project. */
export function otherFolderName(project: ProjectSummary): string | null {
  if (!project.folder || project.status === "folder-missing") return null;
  const folder = folderNameOf(project);
  return folder === project.name ? null : folder;
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : "Something went wrong.";
}
