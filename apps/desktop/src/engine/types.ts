// The only way the UI reaches the engine. The desktop build implements this over the Tauri
// commands in `src-tauri/src/commands.rs`, which return `register_core::engine`'s types as
// JSON; the browser build and the tests use `MockEngine`.
//
// Times are ISO 8601 strings, sizes are bytes, paths inside a project are `/`-separated and
// relative to the project folder. Absent values are `null`.

import type { Ended, InviteMade, InvitePart, Member, MemberId, OwnerDevices } from "./memberTypes";
import type {
  AbsentAnswer,
  Activity,
  AddingProject,
  Applied,
  BackupInfo,
  ChangePreview,
  ConflictChoice,
  ErasePreview,
  FileProblem,
  FolderComparison,
  LeftOver,
  NewFolder,
  OnProgress,
  ProjectDetail,
  ProjectId,
  ProjectList,
  ProjectSummary,
  Restored,
  SharePreview,
  StorageUsage,
  VersionInfo,
} from "./projectTypes";
import type {
  CreateRegisterInput,
  FolderFor,
  IdentityChoice,
  InviteDetails,
  OwnedDetails,
  OwnerAccessMode,
  OwnerAccessReplaced,
  RegisterEntry,
  RegisterId,
  RegisterInfo,
  SetupDetails,
  SetupProvider,
  StorageProvider,
  StorageSetup,
  TrashRetention,
} from "./registerTypes";
import { setupProviders } from "./registerTypes";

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
  /** `refused`: the storage was reached and refused this computer's access. */
  | { type: "failed"; project: ProjectId | null; refused: boolean; reason: string };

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
  | "unsupported"
  | "access-denied"
  /** Refused, but given so recently that it may still have to become active. */
  | "access-not-active"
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

export function requireSetupProvider(provider: StorageProvider): SetupProvider {
  const supported = setupProviders.find((option) => option === provider);
  if (!supported) {
    throw new EngineError(
      "unsupported",
      "This isn’t possible with this kind of online storage yet.",
    );
  }
  return supported;
}

export interface Engine {
  appInfo(): Promise<AppInfo>;
  listRegisters(): Promise<RegisterEntry[]>;
  /** Opens the provider's setup page and returns the command to run there, which names this
   * computer `computer` where the storage keeps names. */
  openStorageSetup(provider: SetupProvider, computer: string | null): Promise<StorageSetup>;
  /** Native folder picker; `null` when cancelled. Only folders chosen here can become
   * registers. */
  chooseFolder(target: FolderFor): Promise<string | null>;
  /** Checks the setup code against the chosen provider and keeps it for `createRegister`, so
   * the UI can let go of it. A trial uses an empty code and no provider. */
  checkSetupCode(setupCode: string, provider: SetupProvider | null): Promise<SetupDetails>;
  forgetSetupCode(attemptId: number): Promise<void>;
  /** Creates a register with the setup and folder checked for this attempt. */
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
  /** Returns the attempt ID for replacing access to this folder. Trials use an empty code. */
  checkOwnerSetupCode(folder: string, setupCode: string): Promise<number>;
  /** Makes the checked setup code this computer's owner access to the register in
   * `folder`, and opens the register with it. The code stays kept when this fails. */
  replaceOwnerAccess(attemptId: number, folder: string): Promise<OwnerAccessReplaced>;
  /** For an owner opening a register they own on this computer: opens the provider's page and
   * returns the command that makes a setup code there. With "replace-all", making it ends the
   * owner's access on every other computer; "add-one", offered by Amazon, keeps it. */
  openOwnedRegisterSetup(
    provider: SetupProvider,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup>;
  /** Keeps the code and returns the id to use for checking, opening or discarding it. */
  beginOwnedCheck(setupCode: string): Promise<number>;
  forgetOwnedCheck(checkId: number): Promise<void>;
  /** Where the code leads and who the owner can be. Refused for a register already in the list. */
  checkOwnedSetupCode(checkId: number): Promise<OwnedDetails>;
  /** Opens only the register shown by this check. A failed opening can be retried. */
  openAsOwner(
    checkId: number,
    identity: IdentityChoice,
    folder: string,
  ): Promise<OwnerAccessReplaced>;
  /** Keeps the code and passphrase for one check, optionally for an existing folder. */
  beginInviteCheck(
    inviteCode: string,
    passphrase: string | null,
    rejoinFolder: string | null,
  ): Promise<number>;
  checkInvite(checkId: number): Promise<InviteDetails>;
  forgetInvite(checkId: number): Promise<void>;
  joinRegister(checkId: number, folder: string): Promise<RegisterInfo>;
  /** Replaces access only for the same listed folder, register and storage. */
  joinAgain(checkId: number, folder: string): Promise<RegisterInfo>;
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
