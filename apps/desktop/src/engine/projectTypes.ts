import type { Member } from "./memberTypes";

export type ProjectId = string;

/** The local states from `docs/architecture.md`, plus the trash. */
export type ProjectStatus =
  | "not-downloaded"
  | "up-to-date"
  | "local-changes"
  | "update-available"
  | "local-changes-and-update"
  | "in-trash"
  | "folder-unavailable"
  | "folder-missing"
  /** The folder was missing and a folder is at its name again that isn't what this computer
   * had. Nothing uses it until it's compared with `localVersion`. */
  | "folder-returned";

export interface ChangeCounts {
  added: number;
  changed: number;
  removed: number;
}

export interface VersionInfo {
  number: number;
  author: Member;
  /** The author's clock. */
  createdAt: string;
  /** When the online storage received it, where known. */
  publishedAt: string | null;
  message: string;
  restoredFrom: number | null;
  /** This version moved the project to the trash. */
  deleted: boolean;
  /** Compared with the version before it. */
  changes: ChangeCounts;
  sizeBytes: number;
}

/** Another member has unshared changes in this project. */
export interface Activity {
  member: Member;
  since: string;
  /** This person, working on another of their computers. */
  elsewhere: boolean;
}

export interface ProjectSummary {
  id: ProjectId;
  name: string;
  status: ProjectStatus;
  latest: VersionInfo;
  /** Version the local folder is based on; null when not downloaded. */
  localVersion: number | null;
  /** Present for "local-changes" and "local-changes-and-update". */
  localChanges: ChangeCounts | null;
  /** Present for "in-trash". */
  trashedAt: string | null;
  /** When a project in the trash will be erased for good; null when it is kept until the
   * owner erases it. */
  erasedOn: string | null;
  /** The project folder, when the project is on this computer; for "folder-missing", where it
   * was. */
  folder: string | null;
  /** For "folder-unavailable": the shortcut in the way, relative to the register folder. */
  link: string | null;
  /** For "not-downloaded": a folder of the project's name with files in it is already in the
   * register. It is compared with the shared version before it becomes the project's folder. */
  existingFolder: boolean;
  /** Other members with unshared changes. */
  activity: Activity[];
}

/** A project whose latest version this app cannot read. */
export interface UnreadableProject {
  id: ProjectId;
  latest: number;
  reason: string;
}

export interface ProjectList {
  /** Including those in the trash. */
  projects: ProjectSummary[];
  unreadable: UnreadableProject[];
  /** Folders being shared for the first time; nobody else sees them yet. */
  adding: AddingProject[];
}

/** A folder being shared for the first time on this computer. */
export interface AddingProject {
  /** The project's id once it is shared. */
  id: ProjectId;
  name: string;
  folder: string;
  /** The note for version 1. */
  message: string;
}

export interface UnreadableVersion {
  number: number;
  publishedAt: string;
  reason: string;
}

export interface ProjectDetail extends ProjectSummary {
  /** Newest first. */
  versions: VersionInfo[];
  unreadableVersions: UnreadableVersion[];
  /** Unshared changes in the local folder compared with `localVersion`. */
  localFileChanges: FileChange[];
  /** Files in the local folder that block sharing. */
  problems: FileProblem[];
}

type FileChangeKind = "added" | "changed" | "removed";

export interface FileChange {
  path: string;
  kind: FileChangeKind;
  sizeBytes: number;
}

/** Something in the folder that blocks sharing. */
export interface FileProblem {
  path: string;
  reason:
    | "name-not-portable"
    /** Same name as `otherPath` on macOS or Windows (case or accent encoding). */
    | "differs-only-by-case"
    /** A symbolic link, alias or junction; it is not followed. */
    | "link"
    | "unreadable"
    /** Changed while being read, usually because an app is still saving it. */
    | "still-being-saved";
  otherPath: string | null;
}

/** From the project's profile; never blocks sharing. `set` is a Live Set in the project. */
export type Warning =
  | { kind: "sample_outside_project"; set: string; sample: string; pack: string | null }
  | { kind: "sample_missing"; set: string; sample: string }
  | { kind: "set_unreadable"; set: string; reason: string };

export interface LiveSetInfo {
  path: string;
  /** Null when the set could not be read. Members with an older Live cannot open it. */
  savedWith: { major: number; minor: number; patch: number } | null;
}

export interface SharePreview {
  /** Number the new version will get. */
  nextVersion: number;
  changes: FileChange[];
  uploadBytes: number;
  problems: FileProblem[];
  warnings: Warning[];
  liveSets: LiveSetInfo[];
}

export type ConflictChoice = "keep-both" | "keep-mine" | "take-theirs";

export interface Conflict {
  path: string;
  /** Who shared the newer version. */
  theirs: Member;
  /** Null when you removed the file. */
  mineModifiedAt: string | null;
  /** Null when they removed the file. */
  theirsSizeBytes: number | null;
  choice: ConflictChoice;
  /** Where your file is kept with "keep-both". */
  copy: string | null;
}

/** What "get latest" or "restore" would do to the local folder. */
export interface ComparedFile {
  path: string;
  sizeBytes: number;
}

/** What happens to the files a folder that came back lacks. */
export type AbsentFiles = "bring-back" | "keep-removed";

/** The answer for the files a folder that came back lacks, with the files that were shown:
 * the comparison's `onlyShared`. If the folder lacks others by then, nothing changes. */
export interface AbsentAnswer {
  choice: AbsentFiles;
  files: string[];
}

/** A folder of a project's name compared with the shared version. Nothing in it changed. */
export interface FolderComparison {
  /** Using the folder makes it this version. */
  targetVersion: number;
  /** The folder compared, directly in the register folder. */
  folder: string;
  /** The project's own folder, back after it was missing, compared with the version this
   * computer had. `onlyShared` are then the files it lacks, and using it needs an
   * `AbsentFiles` answer when there are any. */
  folderReturned: boolean;
  /** The folder that came back was read in full and is just as this computer had it: it's the
   * project's folder again and nothing needs choosing. */
  reconnected: boolean;
  same: ComparedFile[];
  /** Added to the folder, unless it came back and they stay removed. */
  onlyShared: ComparedFile[];
  /** Stay as they are and become your changes. */
  onlyHere: ComparedFile[];
  /** Different on both sides; `theirs` is who shared the compared version. */
  conflicts: Conflict[];
  /** At most this much; content found in the folder under any name is copied instead. */
  downloadBytes: number;
  /** False when no file in the folder holds anything of the shared version. */
  inCommon: boolean;
  /** The kind of project, such as "ableton-live" or "generic". */
  profile: string;
  /** Identifies the files the comparison read; using the folder passes it back, so a folder
   * that changed since is compared again. */
  shown: string;
}

export interface ChangePreview {
  /** Version the folder will match afterwards. */
  targetVersion: number;
  changes: FileChange[];
  /** Local files with unshared content that will be replaced or removed; they go to a
   * backup first. */
  backedUp: string[];
  /** Local changes that stay as they are. */
  keptLocal: string[];
  conflicts: Conflict[];
  downloadBytes: number;
  /** Whether a restore shares a new version; false when the latest already matches. */
  publishes: boolean;
}

/** A folder inside the register that is not a project yet. */
export interface NewFolder {
  name: string;
  fileCount: number;
  sizeBytes: number;
  /** A project whose folder is missing and whose files are all in this folder by name: most
   * likely that folder, renamed or moved. */
  missingProject: string | null;
  /** That project, which can use this folder instead. */
  missingProjectId: string | null;
}

/** Files the app moved aside because nobody else had their content. */
export interface BackupInfo {
  id: string;
  createdAt: string;
  folder: string;
  /** Relative to `folder`; the first part is the project folder. */
  files: string[];
  sizeBytes: number;
}

/** Content an interrupted download or update left behind. */
export interface StagedContent {
  project: ProjectId;
  sizeBytes: number;
  folder: string;
}

export interface LeftOver {
  backupsFolder: string;
  /** Oldest first. */
  backups: BackupInfo[];
  staged: StagedContent[];
}

/** After a download or an update. */
export interface Applied {
  version: number;
  /** Where files with unshared content went, if any had to make way. */
  backup: BackupInfo | null;
}

export interface Restored {
  /** The new version, or the latest when it already had this content. */
  version: VersionInfo;
  published: boolean;
  backup: BackupInfo | null;
}

/** Everything a project stores: all its versions and their files. Erasing it frees this. */
interface ProjectStorage {
  id: ProjectId;
  name: string;
  inTrash: boolean;
  versions: number;
  sizeBytes: number;
}

/** How much the register takes in its online storage. */
export interface StorageUsage {
  /** Sorted by name. */
  projects: ProjectStorage[];
  totalBytes: number;
}

/** What erasing a project removes for good. */
export interface ErasePreview {
  project: ProjectId;
  name: string;
  versions: number;
  freesBytes: number;
}

export interface Progress {
  phase: "waiting" | "preparing" | "reading" | "uploading" | "downloading" | "finishing";
  doneBytes: number;
  totalBytes: number;
  doneFiles: number;
  totalFiles: number;
}

export type OnProgress = (progress: Progress) => void;
