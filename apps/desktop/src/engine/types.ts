// The only way the UI reaches the engine. The desktop build implements this over the Tauri
// commands in `src-tauri/src/commands.rs`, which return `register_core::engine`'s types as
// JSON; the browser build and the tests use `MockEngine`.
//
// Times are ISO 8601 strings, sizes are bytes, paths inside a project are `/`-separated and
// relative to the project folder. Absent values are `null`.

export type RegisterId = string;
type ProjectId = string;
type MemberId = string;

export interface Member {
  id: MemberId;
  name: string;
}

export interface AppInfo {
  /** Started with a local folder standing in for the online storage. */
  trial: boolean;
  version: string;
  /** False for builds made without an update address: they never look for newer versions. */
  checksForUpdates: boolean;
  /** False where a saved file takes the access rules of its folder (Windows). */
  savesPrivateFiles: boolean;
  /** What the system calls this computer, offered as its name for the owner's other computers. */
  computerName: string | null;
}

export type UpdateCheck =
  | { state: "off" }
  | { state: "up-to-date" }
  | { state: "available"; version: string; notes: string | null };

export type StorageProvider = "google" | "amazon" | "azure";

/** How the owner gets fresh owner access: ending it on every other computer, or for one more. */
export type OwnerAccessMode = "replace-all" | "add-one";

/** Where a register is stored. */
export interface Storage {
  provider: StorageProvider;
  name: string;
  /** Set for services other than the provider's own. */
  host: string | null;
}

export interface RegisterInfo {
  id: RegisterId;
  name: string;
  /** Local folder that holds the register's projects. */
  folder: string;
  me: Member;
  isOwner: boolean;
  storage: Storage;
}

/** A register in this computer's list. One that cannot be opened stays listed so it can be
 * found again or removed. */
export type RegisterEntry =
  | { state: "open"; register: RegisterInfo }
  | {
      state: "unavailable";
      folder: string;
      /** "owner-access-lost": the owner's register, without the owner's access; it can be
       * replaced with `replaceOwnerAccess`. "no-access": a member's register without saved
       * access; `joinAgain` gives it new access. */
      reason: "folder-missing" | "no-access" | "owner-access-lost" | "damaged";
      message: string;
    };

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

export interface InviteDetails {
  register: RegisterId;
  registerName: string;
  /** Who the owner invited; joining makes this computer act as them. */
  member: Member;
  storage: Storage;
}

/** Where a checked setup code leads. The engine keeps the code for `createRegister`. */
export interface SetupDetails {
  storage: Storage;
}

/** How long projects stay in the trash before they are erased for good. */
export type TrashRetention = { days: number } | "never";

/** An invite the owner just made. The code stays in the engine for `copyInvite` and
 * `saveInvite`. */
export interface InviteMade {
  member: string;
  /** Made up by the engine; shown once, to be sent separately from the code. */
  passphrase: string | null;
  codeLength: number;
}

export type InvitePart = "code" | "passphrase";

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

export interface StorageSetup {
  provider: StorageProvider;
  url: string;
  /** To run on the page at `url`. */
  command: string;
}

/** Someone who shared versions in a register, whom its owner can be on this computer. Names are
 * self-declared, as every author's is. */
export interface KnownIdentity {
  /** With the name of their latest version. */
  member: Member;
  versions: number;
  lastShared: string;
}

/** Where a setup code for a register the owner has elsewhere leads. The engine keeps the code and
 * what it found for `openAsOwner`. */
export interface OwnedDetails {
  registerName: string;
  storage: Storage;
  /** Most recently shared first. */
  identities: KnownIdentity[];
  /** Safety settings the online storage lacks, in plain words. */
  storageProblems: string[];
  /** False when Google could not be asked whether the access can add and remove people. */
  membersConfirmed: boolean;
}

/** Who the owner is on this computer: one of `OwnedDetails.identities`, or someone new. */
/** One of the owner's computers with owner access, as the storage lists them. */
export interface OwnerDevice {
  /** Means something only to the kind of storage that gave it. */
  id: string;
  /** What the owner called the computer, where the storage keeps it. */
  name: string | null;
  added: string | null;
  thisComputer: boolean;
}

export interface OwnerDevices {
  devices: OwnerDevice[];
  /** How soon a computer whose owner access was ended stops reaching the storage. */
  endingTakesEffect: "within-a-minute" | "within-an-hour";
}

/** "this-computer": this computer lost its owner access; the register stays in the list
 * without it. */
export type Ended = "another-computer" | "this-computer";

export type IdentityChoice = { kind: "known"; member: string } | { kind: "new"; name: string };

export interface OwnerAccessReplaced {
  register: RegisterInfo;
  /** Safety settings the online storage lacks, in plain words. */
  storageProblems: string[];
  /** False when Google could not be asked whether the new access can add and remove people. */
  membersConfirmed: boolean;
}

export interface Progress {
  phase: "waiting" | "preparing" | "reading" | "uploading" | "downloading" | "finishing";
  doneBytes: number;
  totalBytes: number;
  doneFiles: number;
  totalFiles: number;
}

export type OnProgress = (progress: Progress) => void;

export interface CreateRegisterInput {
  name: string;
  myName: string;
  folder: string;
  trashRetention: TrashRetention;
}

/** What a register's background monitor reports. */
export type ActivityUpdate =
  | { type: "watching"; watching: boolean }
  | { type: "local-changes"; project: ProjectId; hasChanges: boolean; others: Activity[] }
  | {
      type: "polled";
      latestChanged: { project: ProjectId; latest: number }[];
      newerVersions: { project: ProjectId; localVersion: number; latest: number }[];
      activityChanged: { project: ProjectId; others: Activity[] }[];
    }
  | { type: "failed"; project: ProjectId | null; reason: string };

/** A version as the app tells about it: which project, who shared it, their note. */
export interface SharedVersion {
  project: ProjectId;
  name: string;
  number: number;
  author: Member;
  message: string;
  /** Moved the project to the trash. */
  deleted: boolean;
}

/** Something about other members' work, decided by the app. While the window is in the
 * background the system also shows it, if the person allows. */
export type Notice =
  /** The person just started changing a project that others are changing too. */
  | { kind: "both-changing"; project: ProjectId; name: string; others: Activity[] }
  /** Others shared new versions of projects on this computer. */
  | { kind: "new-versions"; versions: SharedVersion[] };

/** Where a clicked system notification leads; no register means the list of registers. */
interface NoticeTarget {
  register: RegisterId | null;
  project: ProjectId | null;
}

export interface NotificationSettings {
  /** System notifications while the window is in the background. Kept on this computer. */
  enabled: boolean;
  /** The system does not let Register show them; the app shows them inside anyway. */
  blocked: boolean;
}

export type EngineEvent =
  | { type: "registers-changed" }
  /** The app changed a register's projects itself. */
  | { type: "projects-changed"; register: RegisterId }
  | { type: "activity"; register: RegisterId; update: ActivityUpdate }
  | { type: "notice"; register: RegisterId; notice: Notice }
  /** A system notification was clicked. */
  | { type: "show"; target: NoticeTarget };

type EngineErrorKind =
  | "newer-version-exists"
  | "blocked-by-files"
  | "offline"
  | "invite-code-invalid"
  | "passphrase-needed"
  | "passphrase-wrong"
  | "setup-code-invalid"
  | "already-joined"
  | "not-joined"
  | "folder-in-use"
  | "folder-not-empty"
  | "unshared-changes"
  | "choose-folder"
  | "trial-mode"
  | "storage-not-ready"
  | "storage-in-use"
  | "not-owner"
  | "access-denied"
  | "owner-access-missing"
  | "owner-devices-unsupported"
  | "needs-storage-update"
  | "unknown-device"
  | "setup-code-other"
  | "setup-code-refused"
  | "invite-other"
  | "invite-refused"
  | (string & {});

export class EngineError extends Error {
  constructor(
    readonly kind: EngineErrorKind,
    message: string,
    /** For "blocked-by-files": the files to sort out. */
    readonly problems: FileProblem[] = [],
  ) {
    super(message);
    this.name = "EngineError";
  }
}

export interface Engine {
  appInfo(): Promise<AppInfo>;
  listRegisters(): Promise<RegisterEntry[]>;
  /** Opens the provider's setup page and returns the command to run there, which names this
   * computer `computer` where the storage keeps names. */
  openStorageSetup(provider: StorageProvider, computer: string | null): Promise<StorageSetup>;
  /** Native folder picker; `null` when cancelled. Only folders chosen here can become
   * registers. */
  chooseFolder(): Promise<string | null>;
  /** Where a setup code leads. The engine keeps the code for `createRegister`, so the UI can
   * let go of it. Refused with "trial-mode" in a trial, which needs no code. */
  checkSetupCode(setupCode: string): Promise<SetupDetails>;
  forgetSetupCode(): Promise<void>;
  /** Creates a register in the storage of the setup code last checked. */
  createRegister(input: CreateRegisterInput): Promise<RegisterInfo>;
  /** For the owner of the register in `folder`, open or not: the provider's page and the
   * command that makes a new setup code there, without opening it. */
  ownerAccessSteps(folder: string): Promise<StorageSetup>;
  /** The same, opening the provider's page, in `mode` and naming this computer `computer`. */
  openOwnerAccessSetup(
    folder: string,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup>;
  /** The engine keeps the code for `replaceOwnerAccess`, so the UI can let go of it. Refused
   * with "trial-mode" in a trial, which needs no code. `forgetSetupCode` lets go of it. */
  checkOwnerSetupCode(folder: string, setupCode: string): Promise<void>;
  /** Makes the setup code last checked this computer's owner access to the register in
   * `folder`, and opens the register with it. The code stays kept when this fails. */
  replaceOwnerAccess(folder: string): Promise<OwnerAccessReplaced>;
  /** For an owner opening a register they own on this computer: opens the provider's page and
   * returns the command that makes a setup code there. With "replace-all", making it ends the
   * owner's access on every other computer; "add-one", offered by Amazon, keeps it. */
  openOwnedRegisterSetup(
    provider: StorageProvider,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup>;
  /** Where a setup code for a register the owner has elsewhere leads, and who they can be in it.
   * The engine keeps the code and what it found for `openAsOwner`; `forgetSetupCode` lets go of
   * them. In a trial no code is needed. Refused for a register already in the list. */
  checkOwnedSetupCode(setupCode: string): Promise<OwnedDetails>;
  /** Opens the register the setup code last checked leads to, as its owner, in `folder`. The
   * code stays kept when this fails. */
  openAsOwner(identity: IdentityChoice, folder: string): Promise<OwnerAccessReplaced>;
  /** Where an invite code leads. The engine keeps the code for `joinRegister`, so the UI can
   * let go of it. */
  checkInvite(inviteCode: string, passphrase: string | null): Promise<InviteDetails>;
  forgetInvite(): Promise<void>;
  /** Joins with the invite code last checked. */
  joinRegister(folder: string): Promise<RegisterInfo>;
  /** For a member of the register in `folder`, open or not: makes the invite code last checked
   * this computer's access to it, if it is for the same register and online storage. The code
   * stays kept when this fails. */
  joinAgain(folder: string): Promise<RegisterInfo>;
  /** Points a register that could not be opened at the folder it is in now. */
  locateRegister(oldFolder: string, folder: string): Promise<RegisterInfo>;
  /** Takes a register that cannot be opened off the list; its files stay. */
  forgetRegister(folder: string): Promise<void>;
  /** Opens a folder inside an open register in the file manager. */
  showInFileManager(path: string): Promise<void>;

  listProjects(register: RegisterId): Promise<ProjectList>;
  getProject(register: RegisterId, project: ProjectId): Promise<ProjectDetail>;

  listNewFolders(register: RegisterId): Promise<NewFolder[]>;
  /** Folders a project whose folder is missing could use under their own name; those holding
   * its files first. */
  listFoldersFor(register: RegisterId, project: ProjectId): Promise<NewFolder[]>;
  previewAddProject(register: RegisterId, folderName: string): Promise<SharePreview>;
  /** Claims a folder for a new project; it is listed under `adding` until it is shared. */
  startAdd(register: RegisterId, folderName: string, message: string): Promise<AddingProject>;
  /** Waits for the adds before it, then shares the folder as version 1. Rejects with kind
   * "cancelled" when `cancelAdd` stopped it. */
  continueAdd(
    register: RegisterId,
    project: ProjectId,
    onProgress: OnProgress,
  ): Promise<ProjectSummary>;
  /** Stops an add and forgets it; its folder stays as it is. False when the project was
   * shared before it could stop. */
  cancelAdd(register: RegisterId, project: ProjectId): Promise<boolean>;

  download(register: RegisterId, project: ProjectId, onProgress: OnProgress): Promise<Applied>;
  /** For a project not on this computer whose name a folder in the register has: reads every
   * file and compares the folder with the latest version, changing nothing. For a project whose
   * folder came back, or with `folder` for one whose folder is missing, compares that folder
   * with the version this computer had; found as it was, it's the project's folder at once.
   * Rejects with "cancelled" when `cancelCompare` stopped it. */
  compareFolder(
    register: RegisterId,
    project: ProjectId,
    folder: string | null,
    onProgress: OnProgress,
  ): Promise<FolderComparison>;
  cancelCompare(register: RegisterId, project: ProjectId): Promise<void>;
  /** Makes the compared folder the project's folder at `targetVersion`: adds what only the
   * shared version has and settles the files that differ by `choices` (keep both without an
   * entry). Its other files stay as your changes. `shown` is the comparison's: a folder that
   * changed since rejects with "changed-since-compared". */
  useFolder(
    register: RegisterId,
    project: ProjectId,
    targetVersion: number,
    shown: string,
    choices: Record<string, ConflictChoice>,
    absent: AbsentAnswer | null,
    folder: string | null,
    onProgress: OnProgress,
  ): Promise<Applied>;

  previewShare(register: RegisterId, project: ProjectId): Promise<SharePreview>;
  /** Rejects with "newer-version-exists" if someone shared first. */
  share(
    register: RegisterId,
    project: ProjectId,
    message: string,
    onProgress: OnProgress,
  ): Promise<VersionInfo>;

  /** Conflicts without an entry in `choices` keep both files. */
  previewUpdate(
    register: RegisterId,
    project: ProjectId,
    choices: Record<string, ConflictChoice>,
  ): Promise<ChangePreview>;
  /** Brings the folder to `targetVersion`, the version the preview showed. */
  update(
    register: RegisterId,
    project: ProjectId,
    targetVersion: number,
    choices: Record<string, ConflictChoice>,
    onProgress: OnProgress,
  ): Promise<Applied>;

  previewRestore(register: RegisterId, project: ProjectId, version: number): Promise<ChangePreview>;
  /** Makes the folder match `version` and shares that as a new version. */
  restore(
    register: RegisterId,
    project: ProjectId,
    version: number,
    message: string,
    onProgress: OnProgress,
  ): Promise<Restored>;

  /** Removes the local files. Refused with "unshared-changes" unless `discardUnshared`; those
   * changes then stay in the returned backup. */
  freeUpSpace(
    register: RegisterId,
    project: ProjectId,
    discardUnshared: boolean,
  ): Promise<BackupInfo | null>;
  /** Leaves every member's local copy in place until they free up the space. */
  moveToTrash(register: RegisterId, project: ProjectId, message: string): Promise<VersionInfo>;
  putBack(register: RegisterId, project: ProjectId, message: string): Promise<VersionInfo>;

  listLeftOver(register: RegisterId): Promise<LeftOver>;
  removeBackup(register: RegisterId, id: string): Promise<void>;
  removeStaged(register: RegisterId, project: ProjectId): Promise<void>;

  /** For the owner: everyone else who has access. */
  listMembers(register: RegisterId): Promise<Member[]>;
  /** For the owner: the computers with owner access. Refused with "owner-devices-unsupported"
   * where the storage cannot list them, and "needs-storage-update" where it can after an
   * update. */
  ownerDevices(register: RegisterId): Promise<OwnerDevices>;
  /** For the owner: ends one computer's owner access, this one's too. */
  endOwnerDevice(register: RegisterId, device: string): Promise<Ended>;
  /** For the owner: gives `name` access. With `withPassphrase` the engine makes up a passphrase
   * the code needs. */
  invite(register: RegisterId, name: string, withPassphrase: boolean): Promise<InviteMade>;
  /** Puts part of the invite last made on the clipboard. */
  copyInvite(part: InvitePart): Promise<void>;
  /** Saves the invite code last made where the person chooses; the file, or `null` when
   * cancelled. */
  saveInvite(): Promise<string | null>;
  forgetCreatedInvite(): Promise<void>;
  /** For the owner: the member's invite code stops working. Their files stay. */
  removeAccess(register: RegisterId, member: MemberId): Promise<void>;

  trashRetention(register: RegisterId): Promise<TrashRetention>;
  /** For the owner: applies to projects moved to the trash from now on. Returns the setting as
   * stored. */
  setTrashRetention(register: RegisterId, retention: TrashRetention): Promise<TrashRetention>;
  storageUsage(register: RegisterId): Promise<StorageUsage>;
  previewErase(register: RegisterId, project: ProjectId): Promise<ErasePreview>;
  /** For the owner: erases a project in the trash for good. */
  erase(register: RegisterId, project: ProjectId): Promise<ErasePreview>;

  checkForUpdate(): Promise<UpdateCheck>;
  /** Installs the version the last check found and restarts the app; resolves only when that
   * fails to start. */
  installUpdate(): Promise<undefined>;

  notificationSettings(): Promise<NotificationSettings>;
  /** Turning them on asks the system for permission where it expects to be asked. */
  setNotifications(enabled: boolean): Promise<NotificationSettings>;

  subscribe(listener: (event: EngineEvent) => void): () => void;
}
