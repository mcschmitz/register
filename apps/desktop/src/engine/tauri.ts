import { Channel, invoke } from "@tauri-apps/api/core";
import type { InviteMade, OwnerDevices, Ended, InvitePart, Member } from "./memberTypes";
import type {
  AbsentAnswer,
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
  Progress,
  ProjectDetail,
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
  OwnerAccessMode,
  OwnedDetails,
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
import {
  EngineError,
  requireSetupProvider,
  type AppInfo,
  type Engine,
  type EngineEvent,
  type NotificationSettings,
  type UpdateCheck,
} from "./types";

/** The engine in the desktop app: each method is one command in `src-tauri/src/commands.rs`. */
export class TauriEngine implements Engine {
  private listeners = new Set<(event: EngineEvent) => void>();

  constructor() {
    const events = new Channel<EngineEvent>();
    events.onmessage = (event) => {
      this.emit(event);
    };
    void call("subscribe", { events });
  }

  appInfo() {
    return call<AppInfo>("app_info");
  }

  listRegisters() {
    return call<RegisterEntry[]>("list_registers");
  }

  openStorageSetup(provider: SetupProvider, computer: string | null) {
    return setupSteps("open_storage_setup", { provider, computer });
  }

  chooseFolder(target: FolderFor) {
    return call<string | null>("choose_folder", { target });
  }

  checkSetupCode(setupCode: string, provider: SetupProvider | null) {
    return call<SetupDetails>("check_setup_code", { setupCode, provider });
  }

  forgetSetupCode(attemptId: number) {
    return call<undefined>("forget_setup_code", { attemptId });
  }

  createRegister(input: CreateRegisterInput) {
    return call<RegisterInfo>("create_register", { input });
  }

  ownerAccessSteps(folder: string) {
    return setupSteps("owner_access_steps", { folder });
  }

  openOwnerAccessSetup(folder: string, mode: OwnerAccessMode, computer: string | null) {
    return setupSteps("open_owner_access_setup", { folder, mode, computer });
  }

  checkOwnerSetupCode(folder: string, setupCode: string) {
    return call<number>("check_owner_setup_code", { folder, setupCode });
  }

  replaceOwnerAccess(attemptId: number, folder: string) {
    return call<OwnerAccessReplaced>("replace_owner_access", { attemptId, folder });
  }

  openOwnedRegisterSetup(provider: SetupProvider, mode: OwnerAccessMode, computer: string | null) {
    return setupSteps("open_owned_register_setup", { provider, mode, computer });
  }

  beginOwnedCheck(setupCode: string) {
    return call<number>("begin_owned_check", { setupCode });
  }

  forgetOwnedCheck(checkId: number) {
    return call<undefined>("forget_owned_check", { checkId });
  }

  checkOwnedSetupCode(checkId: number) {
    return call<OwnedDetails>("check_owned_setup_code", { checkId });
  }

  openAsOwner(checkId: number, identity: IdentityChoice, folder: string) {
    return call<OwnerAccessReplaced>("open_as_owner", { checkId, identity, folder });
  }

  beginInviteCheck(inviteCode: string, passphrase: string | null, rejoinFolder: string | null) {
    return call<number>("begin_invite_check", { inviteCode, passphrase, rejoinFolder });
  }

  checkInvite(checkId: number) {
    return call<InviteDetails>("check_invite", { checkId });
  }

  forgetInvite(checkId: number) {
    return call<undefined>("forget_invite", { checkId });
  }

  joinRegister(checkId: number, folder: string) {
    return call<RegisterInfo>("join_register", { checkId, folder });
  }

  joinAgain(checkId: number, folder: string) {
    return call<RegisterInfo>("join_again", { checkId, folder });
  }

  locateRegister(oldFolder: string, folder: string) {
    return call<RegisterInfo>("locate_register", { old: oldFolder, folder });
  }

  forgetRegister(folder: string) {
    return call<undefined>("forget_register", { folder });
  }

  showInFileManager(path: string) {
    return call<undefined>("show_in_file_manager", { path });
  }

  listProjects(register: RegisterId) {
    return call<ProjectList>("list_projects", { register });
  }

  getProject(register: RegisterId, project: string) {
    return call<ProjectDetail>("get_project", { register, project });
  }

  listNewFolders(register: RegisterId) {
    return call<NewFolder[]>("list_new_folders", { register });
  }

  listFoldersFor(register: RegisterId, project: string) {
    return call<NewFolder[]>("list_folders_for", { register, project });
  }

  previewAddProject(register: RegisterId, folder: string) {
    return call<SharePreview>("preview_add", { register, folder });
  }

  startAdd(register: RegisterId, folder: string, message: string) {
    return this.change<AddingProject>(register, "start_add", { register, folder, message });
  }

  continueAdd(register: RegisterId, project: string, onProgress: OnProgress) {
    return this.change<ProjectSummary>(register, "continue_add", {
      register,
      project,
      onProgress: progress(onProgress),
    });
  }

  cancelAdd(register: RegisterId, project: string) {
    return this.change<boolean>(register, "cancel_add", { register, project });
  }

  download(register: RegisterId, project: string, onProgress: OnProgress) {
    return this.change<Applied>(register, "download", {
      register,
      project,
      onProgress: progress(onProgress),
    });
  }

  /** Changes nothing, except that a folder that came back as it was is the project's again. */
  compareFolder(
    register: RegisterId,
    project: string,
    folder: string | null,
    onProgress: OnProgress,
  ) {
    return this.change<FolderComparison>(register, "compare_folder", {
      register,
      project,
      folder,
      onProgress: progress(onProgress),
    });
  }

  cancelCompare(register: RegisterId, project: string) {
    return call<undefined>("cancel_compare", { register, project });
  }

  useFolder(
    register: RegisterId,
    project: string,
    to: number,
    shown: string,
    choices: Record<string, ConflictChoice>,
    absent: AbsentAnswer | null,
    folder: string | null,
    onProgress: OnProgress,
  ) {
    return this.change<Applied>(register, "use_folder", {
      register,
      project,
      settled: { to, shown, choices, absent, folder },
      onProgress: progress(onProgress),
    });
  }

  previewShare(register: RegisterId, project: string) {
    return call<SharePreview>("preview_share", { register, project });
  }

  share(register: RegisterId, project: string, message: string, onProgress: OnProgress) {
    return this.change<VersionInfo>(register, "share", {
      register,
      project,
      message,
      onProgress: progress(onProgress),
    });
  }

  previewUpdate(register: RegisterId, project: string, choices: Record<string, ConflictChoice>) {
    return call<ChangePreview>("preview_update", { register, project, choices });
  }

  update(
    register: RegisterId,
    project: string,
    targetVersion: number,
    choices: Record<string, ConflictChoice>,
    onProgress: OnProgress,
  ) {
    return this.change<Applied>(register, "update", {
      register,
      project,
      to: targetVersion,
      choices,
      onProgress: progress(onProgress),
    });
  }

  previewRestore(register: RegisterId, project: string, version: number) {
    return call<ChangePreview>("preview_restore", { register, project, version });
  }

  restore(
    register: RegisterId,
    project: string,
    version: number,
    message: string,
    onProgress: OnProgress,
  ) {
    return this.change<Restored>(register, "restore", {
      register,
      project,
      version,
      message,
      onProgress: progress(onProgress),
    });
  }

  freeUpSpace(register: RegisterId, project: string, discardUnshared: boolean) {
    return this.change<BackupInfo | null>(register, "free_up_space", {
      register,
      project,
      discardUnshared,
    });
  }

  moveToTrash(register: RegisterId, project: string, message: string) {
    return this.change<VersionInfo>(register, "move_to_trash", { register, project, message });
  }

  putBack(register: RegisterId, project: string, message: string) {
    return this.change<VersionInfo>(register, "put_back", { register, project, message });
  }

  listLeftOver(register: RegisterId) {
    return call<LeftOver>("left_over", { register });
  }

  removeBackup(register: RegisterId, id: string) {
    return this.change<undefined>(register, "remove_backup", { register, id });
  }

  removeStaged(register: RegisterId, project: string) {
    return this.change<undefined>(register, "remove_staged", { register, project });
  }

  listMembers(register: RegisterId) {
    return call<Member[]>("list_members", { register });
  }

  ownerDevices(register: RegisterId) {
    return call<OwnerDevices>("owner_devices", { register });
  }

  endOwnerDevice(register: RegisterId, device: string) {
    return call<Ended>("end_owner_device", { register, device });
  }

  invite(register: RegisterId, name: string, withPassphrase: boolean) {
    return call<InviteMade>("invite_member", { register, name, withPassphrase });
  }

  copyInvite(part: InvitePart) {
    return call<undefined>("copy_invite", { part });
  }

  saveInvite() {
    return call<string | null>("save_invite");
  }

  forgetCreatedInvite() {
    return call<undefined>("forget_created_invite");
  }

  removeAccess(register: RegisterId, member: string) {
    return call<undefined>("remove_access", { register, member });
  }

  trashRetention(register: RegisterId) {
    return call<TrashRetention>("trash_retention", { register });
  }

  setTrashRetention(register: RegisterId, retention: TrashRetention) {
    return this.change<TrashRetention>(register, "set_trash_retention", { register, retention });
  }

  storageUsage(register: RegisterId) {
    return call<StorageUsage>("storage_usage", { register });
  }

  previewErase(register: RegisterId, project: string) {
    return call<ErasePreview>("preview_erase", { register, project });
  }

  erase(register: RegisterId, project: string) {
    return this.change<ErasePreview>(register, "erase", { register, project });
  }

  checkForUpdate() {
    return call<UpdateCheck>("check_for_update");
  }

  installUpdate() {
    return call<undefined>("install_update");
  }

  notificationSettings() {
    return call<NotificationSettings>("notification_settings");
  }

  setNotifications(enabled: boolean) {
    return call<NotificationSettings>("set_notifications", { enabled });
  }

  subscribe(listener: (event: EngineEvent) => void) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** Runs a command that changes the register and tells listeners, whatever the outcome. */
  private async change<T>(register: RegisterId, command: string, args: Record<string, unknown>) {
    try {
      return await call<T>(command, args);
    } finally {
      this.emit({ type: "projects-changed", register });
    }
  }

  private emit(event: EngineEvent) {
    for (const listener of this.listeners) listener(event);
  }
}

function progress(onProgress: OnProgress) {
  const channel = new Channel<Progress>();
  channel.onmessage = onProgress;
  return channel;
}

async function setupSteps(command: string, args: Record<string, unknown>): Promise<StorageSetup> {
  const steps = await call<Omit<StorageSetup, "provider"> & { provider: StorageProvider }>(
    command,
    args,
  );
  return { ...steps, provider: requireSetupProvider(steps.provider) };
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw asEngineError(error);
  }
}

/** Commands fail with `{ kind, message, problems? }`; anything else is a bug or a rejected argument. */
function asEngineError(error: unknown): EngineError {
  if (
    typeof error === "object" &&
    error !== null &&
    "kind" in error &&
    "message" in error &&
    typeof error.kind === "string" &&
    typeof error.message === "string"
  ) {
    const problems = "problems" in error && Array.isArray(error.problems) ? error.problems : [];
    return new EngineError(error.kind, error.message, problems as FileProblem[]);
  }
  return new EngineError("unknown", "Something went wrong. Try again, or restart Register.");
}
