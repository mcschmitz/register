// The only way the UI reaches the engine. The browser build uses `MockEngine`; the
// desktop build will implement this over Tauri commands (#9).
//
// Times are ISO 8601 strings, sizes are bytes, paths are `/`-separated and relative
// to the project folder.

export type RegisterId = string;
export type ProjectId = string;
export type MemberId = string;

export interface Member {
  id: MemberId;
  name: string;
}

export interface RegisterSummary {
  id: RegisterId;
  name: string;
  /** Local folder that holds the register's projects. */
  folder: string;
  me: Member;
  isOwner: boolean;
  projectCount: number;
  /** Projects that have a newer version or unshared changes. */
  needsAttention: number;
  /** Days a project stays in the trash before the owner's app erases it. */
  trashRetentionDays: number;
}

/** The local states from `docs/architecture.md`, plus the trash. */
export type ProjectStatus =
  | "not-downloaded"
  | "up-to-date"
  | "local-changes"
  | "update-available"
  | "local-changes-and-update"
  | "in-trash";

export interface VersionInfo {
  number: number;
  author: Member;
  createdAt: string;
  message: string;
  restoredFrom?: number;
  /** This version moved the project to the trash. */
  deleted: boolean;
  /** Compared with the version before it. */
  changes: ChangeCounts;
  sizeBytes: number;
}

export interface ChangeCounts {
  added: number;
  changed: number;
  removed: number;
}

/** Another member has unshared changes in this project. */
export interface Activity {
  member: Member;
  since: string;
}

export interface ProjectSummary {
  id: ProjectId;
  name: string;
  status: ProjectStatus;
  latest: VersionInfo;
  /** Version the local folder is based on; absent when not downloaded. */
  localVersion?: number;
  /** Present for "local-changes" and "local-changes-and-update". */
  localChanges?: ChangeCounts;
  activity: Activity[];
  /** Present for "in-trash". */
  trashedAt?: string;
}

export interface ProjectDetail extends ProjectSummary {
  /** Newest first. */
  versions: VersionInfo[];
  /** Unshared changes in the local folder compared with `localVersion`. */
  localFileChanges: FileChange[];
}

export type FileChangeKind = "added" | "changed" | "removed";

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
  otherPath?: string;
}

export interface SharePreview {
  /** Number the new version will get. */
  nextVersion: number;
  changes: FileChange[];
  uploadBytes: number;
  problems: FileProblem[];
}

export interface Conflict {
  path: string;
  /** Who made the other change. */
  theirs: Member;
  mineModifiedAt: string;
}

export type ConflictChoice = "keep-both" | "keep-mine" | "take-theirs";

/** What "get latest" or "restore" would do to the local folder. */
export interface ChangePreview {
  /** Version the folder will match afterwards. */
  targetVersion: number;
  /** Changes to the local folder. */
  changes: FileChange[];
  /** Local files with unshared content that will be replaced or removed; the engine
   * moves them to the register's backup folder first. */
  backedUp: string[];
  /** Local changes that stay as they are (update only). */
  keptLocal: string[];
  /** Files both sides changed (update only). Default resolution is "keep-both". */
  conflicts: Conflict[];
  downloadBytes: number;
}

/** A folder inside the register that is not a project yet. */
export interface NewFolder {
  name: string;
  fileCount: number;
  sizeBytes: number;
}

export interface Progress {
  phase: "preparing" | "uploading" | "downloading" | "finishing";
  doneBytes: number;
  totalBytes: number;
  doneFiles: number;
  totalFiles: number;
}

export type OnProgress = (progress: Progress) => void;

export type StorageProvider = "google" | "amazon" | "azure";

export interface CreateRegisterInput {
  name: string;
  folder: string;
  myName: string;
  provider: StorageProvider;
  /** Code the provider's setup page shows at the end. */
  setupCode: string;
}

export interface JoinRegisterInput {
  inviteCode: string;
  passphrase?: string;
  folder: string;
  myName: string;
}

export type EngineEvent =
  { type: "registers-changed" } | { type: "projects-changed"; registerId: RegisterId };

export type EngineErrorKind =
  /** Someone shared a version first; get it, then share again. */
  | "newer-version-exists"
  /** Some files block sharing; see `SharePreview.problems`. */
  | "blocked-by-files"
  | "offline"
  | "invite-code-invalid"
  | "passphrase-wrong"
  | "setup-code-invalid"
  | "folder-not-empty"
  | "unknown";

export class EngineError extends Error {
  constructor(
    readonly kind: EngineErrorKind,
    message: string,
  ) {
    super(message);
    this.name = "EngineError";
  }
}

export interface Engine {
  listRegisters(): Promise<RegisterSummary[]>;
  /** Opens the provider's page that sets up storage and shows a setup code. */
  openStorageSetup(provider: StorageProvider): Promise<void>;
  createRegister(input: CreateRegisterInput): Promise<RegisterSummary>;
  joinRegister(input: JoinRegisterInput): Promise<RegisterSummary>;
  /** Native folder picker; `null` when cancelled. */
  chooseFolder(): Promise<string | null>;

  /** All projects, including those in the trash. */
  listProjects(register: RegisterId): Promise<ProjectSummary[]>;
  getProject(register: RegisterId, project: ProjectId): Promise<ProjectDetail>;
  showInFileManager(register: RegisterId, project: ProjectId): Promise<void>;
  /** Opens the register's backup folder in the file manager. */
  showBackups(register: RegisterId): Promise<void>;

  listNewFolders(register: RegisterId): Promise<NewFolder[]>;
  previewAddProject(register: RegisterId, folderName: string): Promise<SharePreview>;
  addProject(
    register: RegisterId,
    folderName: string,
    message: string,
    onProgress: OnProgress,
  ): Promise<ProjectSummary>;

  download(register: RegisterId, project: ProjectId, onProgress: OnProgress): Promise<void>;

  previewShare(register: RegisterId, project: ProjectId): Promise<SharePreview>;
  /** Rejects with "newer-version-exists" if someone shared first. */
  share(
    register: RegisterId,
    project: ProjectId,
    message: string,
    onProgress: OnProgress,
  ): Promise<VersionInfo>;

  previewUpdate(register: RegisterId, project: ProjectId): Promise<ChangePreview>;
  /** Conflicts without an entry in `choices` are resolved with "keep-both". */
  update(
    register: RegisterId,
    project: ProjectId,
    choices: Record<string, ConflictChoice>,
    onProgress: OnProgress,
  ): Promise<void>;

  previewRestore(register: RegisterId, project: ProjectId, version: number): Promise<ChangePreview>;
  /** Makes the folder match `version` and shares that as a new version. */
  restore(
    register: RegisterId,
    project: ProjectId,
    version: number,
    onProgress: OnProgress,
  ): Promise<VersionInfo>;

  /** Removes the local files; unshared changes go to the backup folder first. */
  freeUpSpace(register: RegisterId, project: ProjectId): Promise<void>;
  /** Leaves every member's local copy in place until they free up the space. */
  moveToTrash(register: RegisterId, project: ProjectId): Promise<void>;
  putBack(register: RegisterId, project: ProjectId): Promise<void>;

  subscribe(listener: (event: EngineEvent) => void): () => void;
}
