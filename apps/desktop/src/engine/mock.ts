import {
  type Activity,
  EngineError,
  type AbsentAnswer,
  type AbsentFiles,
  type AddingProject,
  type Applied,
  type AppInfo,
  type BackupInfo,
  type ChangeCounts,
  type ChangePreview,
  type Conflict,
  type ConflictChoice,
  type CreateRegisterInput,
  type Engine,
  type EngineEvent,
  type ErasePreview,
  type FileChange,
  type FileProblem,
  type FolderComparison,
  type IdentityChoice,
  type InviteDetails,
  type InviteMade,
  type LeftOver,
  type LiveSetInfo,
  type Member,
  type NewFolder,
  type NotificationSettings,
  type OnProgress,
  type Progress,
  type OwnedDetails,
  type OwnerAccessMode,
  type OwnerDevice,
  type OwnerDevices,
  type Ended,
  type OwnerAccessReplaced,
  type ProjectDetail,
  type ProjectList,
  type ProjectStatus,
  type ProjectSummary,
  type RegisterEntry,
  type RegisterInfo,
  type Restored,
  type SharedVersion,
  type SetupDetails,
  type SharePreview,
  type StagedContent,
  type Storage,
  type StorageProvider,
  type StorageSetup,
  type StorageUsage,
  type TrashRetention,
  type UnreadableProject,
  type UpdateCheck,
  type VersionInfo,
  type Warning,
} from "./types";

// In-memory stand-in for the engine. It keeps real file lists per version and per local
// folder, so statuses, previews and conflicts follow the rules in docs/architecture.md.

interface FileState {
  size: number;
  /** Stands in for the content hash. */
  content: string;
  problem?: "link" | "unreadable" | "still-being-saved";
}

type Files = Map<string, FileState>;

interface VersionRecord {
  number: number;
  author: Member;
  createdAt: string;
  message: string;
  restoredFrom?: number;
  deleted: boolean;
  /** On a trash marker: the register's setting when it was moved; absent means 30 days. */
  trashDays?: number | null;
  files: Files;
}

interface MockProject {
  id: string;
  name: string;
  versions: VersionRecord[];
  local: { base: number; files: Files } | null;
  /** The local folder was renamed, moved or deleted; `local` is what it last held. */
  folderMissing?: boolean;
  /** After it was missing, a folder is at its name again holding these files, which differ
   * from `local`. Nothing uses it until it's compared. */
  returned?: Files;
  /** The project's folder on this computer when it isn't named like the project. */
  folderName?: string;
  activity: Activity[];
  /** The next share loses the race against another member. */
  loseNextShareTo?: Member;
  /** Versions this app cannot read. */
  unreadable?: number[];
  /** What the project's profile says before sharing. */
  warnings?: Warning[];
  /** A folder of the project's name that is here while the project is not downloaded. */
  existing?: Files;
}

type MockFolder = Omit<NewFolder, "missingProject" | "missingProjectId"> & {
  files: Files;
  warnings?: Warning[];
  /** The first attempt to share it loses the connection part way. */
  dropsConnection?: boolean;
};

interface MockAdding {
  id: string;
  message: string;
  folder: MockFolder;
  /** Bytes an earlier attempt already stored; they are not sent again. */
  stored: number;
  cancelled: boolean;
}

interface MockRegister {
  info: RegisterInfo;
  projects: MockProject[];
  unreadable: UnreadableProject[];
  newFolders: MockFolder[];
  adding: MockAdding[];
  backups: BackupInfo[];
  staged: StagedContent[];
  /** Everyone with access except the owner. */
  members: Member[];
  /** Null keeps projects in the trash until the owner erases them. */
  trashDays: number | null;
  /** The owner's computers, where the storage lists them. */
  ownerDevices?: OwnerDevice[];
}

interface MockOptions {
  scenario?: "demo" | "empty";
  /** Multiplies simulated transfer time; 0 finishes at once. */
  delayScale?: number;
  trial?: boolean;
  /** A newer version the update check finds. */
  newerVersion?: string;
  /** Others start and share work a few seconds after the start, as the monitor would report. */
  simulateOthers?: boolean;
  /** A downloaded project's folder was renamed. */
  missingFolder?: boolean;
  /** A downloaded project's folder was missing and came back with other files. */
  returnedFolder?: boolean;
  /** The owner's main register keeps its files with Amazon Web Services. */
  amazon?: boolean;
}

const INVITED_REGISTER = "Spring Catalogue";
const OWNED_REGISTER = "Riverside Sessions";

export class MockEngine implements Engine {
  private registers: MockRegister[];
  private unavailable: Extract<RegisterEntry, { state: "unavailable" }>[];
  private listeners = new Set<(event: EngineEvent) => void>();
  private readonly delayScale: number;
  private readonly trial: boolean;
  private readonly newerVersion: string | undefined;
  private checkedInvite: { code: string } | null = null;
  private setup: SetupDetails | null = null;
  private ownerSetup: string | null = null;
  private checkedOwned: OwnedDetails | null = null;
  private created: InviteMade | null = null;
  private notifications: NotificationSettings = { enabled: true, blocked: false };
  private nextId = 1;
  /** Projects whose folder comparison was asked to stop. */
  private stopComparing = new Set<string>();
  /** Adds take turns, as in the engine. */
  private addTurn: Promise<unknown> = Promise.resolve();

  constructor(options: MockOptions = {}) {
    this.delayScale = options.delayScale ?? 1;
    this.trial = options.trial ?? false;
    this.newerVersion = options.newerVersion;
    const demo = options.scenario !== "empty";
    this.registers = demo ? demoRegisters() : [];
    if (demo && options.simulateOthers) this.simulateOthers();
    if (demo && options.missingFolder) this.renameAFolder();
    if (demo && options.returnedFolder) this.returnAFolder();
    if (demo && options.amazon) this.keepStudioAtAmazon();
    this.unavailable = demo
      ? [
          {
            state: "unavailable",
            folder: "/Volumes/Backup Drive/Studio Archive",
            reason: "folder-missing",
            message:
              "This folder isn’t a register folder. If you moved the register, choose where it is now.",
          },
          {
            state: "unavailable",
            folder: "/Users/mia/Registers/Spring Catalogue",
            reason: "no-access",
            message:
              "This computer no longer has access to this register. Ask the owner for a new invite code and join again.",
          },
          {
            state: "unavailable",
            folder: "/Users/mia/Registers/Tour Mixes",
            reason: "owner-access-lost",
            message:
              "This computer no longer has your owner access to this register. Replace it with a new setup code; your files and members stay as they are.",
          },
        ]
      : [];
  }

  appInfo(): Promise<AppInfo> {
    return this.settle({
      trial: this.trial,
      version: "0.1.0",
      checksForUpdates: true,
      savesPrivateFiles: true,
      computerName: COMPUTER_NAME,
    });
  }

  listRegisters(): Promise<RegisterEntry[]> {
    return this.settle([
      ...this.registers.map((r): RegisterEntry => ({ state: "open", register: r.info })),
      ...this.unavailable,
    ]);
  }

  openStorageSetup(provider: StorageProvider, computer: string | null): Promise<StorageSetup> {
    return this.settle(setupSteps(provider, "", computer));
  }

  chooseFolder(): Promise<string | null> {
    return this.settle("/Users/mia/Projects/Register");
  }

  async checkSetupCode(setupCode: string): Promise<SetupDetails> {
    await this.wait(300);
    this.setup = null;
    const code = setupCode.trim().toLowerCase();
    if (this.trial) {
      throw new EngineError(
        "trial-mode",
        "This is the trial version of Register. It only works with trial registers, not with real invite or setup codes. Start Register normally to use them.",
      );
    }
    if (code.startsWith("register1-")) {
      throw new EngineError(
        "setup-code-invalid",
        "This is an invite code. Use it to join a register instead.",
      );
    }
    const provider = code.startsWith("register-setup2-")
      ? "amazon"
      : code.startsWith("register-setup1-")
        ? "google"
        : null;
    if (!provider || code.length < 30) {
      throw new EngineError(
        "setup-code-invalid",
        "The setup code is incomplete or was changed. Copy the whole code again.",
      );
    }
    this.setup = { storage: setupStorage[provider] };
    return structuredClone(this.setup);
  }

  forgetSetupCode(): Promise<void> {
    this.setup = null;
    this.ownerSetup = null;
    this.checkedOwned = null;
    return this.settle(undefined);
  }

  openOwnedRegisterSetup(
    provider: StorageProvider,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup> {
    return this.settle(setupSteps(provider, ownerAccessOption(provider, mode), computer));
  }

  async checkOwnedSetupCode(setupCode: string): Promise<OwnedDetails> {
    this.checkedOwned = null;
    let storage: Storage = {
      provider: "amazon",
      name: "local-folder",
      host: "local-folder.invalid",
    };
    if (!this.trial) {
      storage = (await this.checkSetupCode(setupCode)).storage;
      this.setup = null;
    }
    await this.wait(600);
    this.checkedOwned = {
      registerName: OWNED_REGISTER,
      storage,
      identities: [
        { member: ME, versions: 23, lastShared: daysAgo(4) },
        { member: { id: "mem-noor", name: "Noor" }, versions: 6, lastShared: daysAgo(61) },
      ],
      storageProblems: [],
      membersConfirmed: true,
    };
    return structuredClone(this.checkedOwned);
  }

  async openAsOwner(identity: IdentityChoice, folder: string): Promise<OwnerAccessReplaced> {
    await this.wait(600);
    const owned = this.checkedOwned;
    if (!owned) {
      throw new EngineError("setup-code-invalid", "Paste the setup code again, then check it.");
    }
    const me =
      identity.kind === "known"
        ? owned.identities.find((known) => known.member.id === identity.member)?.member
        : { id: this.id("mem"), name: identity.name.trim() };
    if (!me) {
      throw new EngineError("not-an-identity", "Choose one of the names shown, or someone new.");
    }
    this.checkedOwned = null;
    const register = emptyRegister({
      id: this.id("reg"),
      name: owned.registerName,
      folder,
      me,
      isOwner: true,
      storage: owned.storage,
    });
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return structuredClone({
      register: register.info,
      storageProblems: [],
      membersConfirmed: true,
    });
  }

  ownerAccessSteps(folder: string): Promise<StorageSetup> {
    return this.openOwnerAccessSetup(folder, "replace-all", null);
  }

  openOwnerAccessSetup(
    folder: string,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup> {
    const storage =
      this.registers.find((r) => r.info.folder === folder)?.info.storage ?? setupStorage.google;
    const option = ownerAccessOption(storage.provider, mode);
    return this.settle(setupSteps(storage.provider, `${option} ${storage.name}`, computer));
  }

  async checkOwnerSetupCode(folder: string, setupCode: string): Promise<void> {
    this.ownerSetup = null;
    await this.checkSetupCode(setupCode);
    this.setup = null;
    this.ownerSetup = folder;
  }

  async replaceOwnerAccess(folder: string): Promise<OwnerAccessReplaced> {
    await this.wait(600);
    if (!this.trial && this.ownerSetup !== folder) {
      throw new EngineError("setup-code-invalid", "Paste the new setup code again.");
    }
    this.ownerSetup = null;
    const open = this.registers.find((r) => r.info.folder === folder);
    if (open)
      return structuredClone({ register: open.info, storageProblems: [], membersConfirmed: true });
    this.unavailable = this.unavailable.filter((entry) => entry.folder !== folder);
    const register = emptyRegister({
      id: this.id("reg"),
      name: folder.split("/").at(-1) ?? folder,
      folder,
      me: ME,
      isOwner: true,
      storage: { provider: "google", name: "register-k3x9q2mz", host: null },
    });
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return structuredClone({
      register: register.info,
      storageProblems: [],
      membersConfirmed: true,
    });
  }

  async createRegister(input: CreateRegisterInput): Promise<RegisterInfo> {
    await this.wait(900);
    const setup = this.trial
      ? {
          storage: {
            provider: "amazon" as const,
            name: "local-folder",
            host: "local-folder.invalid",
          },
        }
      : this.setup;
    if (!setup) {
      throw new EngineError("setup-code-invalid", "Paste the setup code again, then check it.");
    }
    const register = emptyRegister({
      id: this.id("reg"),
      name: input.name,
      folder: input.folder,
      me: { id: this.id("mem"), name: input.myName },
      isOwner: true,
      storage: setup.storage,
    });
    register.trashDays = input.trashRetention === "never" ? null : input.trashRetention.days;
    this.setup = null;
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return register.info;
  }

  async checkInvite(inviteCode: string, passphrase: string | null): Promise<InviteDetails> {
    await this.wait(300);
    const code = inviteCode.trim();
    this.checkedInvite = null;
    if (code.length < 20) {
      throw new EngineError(
        "invite-code-invalid",
        "The invite code is incomplete or was changed. Copy the whole code again.",
      );
    }
    if (code.startsWith("P") && !passphrase) {
      throw new EngineError(
        "passphrase-needed",
        "This invite code is protected by a passphrase. Enter the passphrase you were given.",
      );
    }
    this.checkedInvite = { code };
    return {
      register: "reg-tour",
      registerName: INVITED_REGISTER,
      member: { id: "mem-mia-tour", name: "Mia" },
      storage: { provider: "google", name: "register-alex-q2v8", host: null },
    };
  }

  forgetInvite(): Promise<void> {
    this.checkedInvite = null;
    return this.settle(undefined);
  }

  async joinRegister(folder: string): Promise<RegisterInfo> {
    await this.wait(600);
    if (!this.checkedInvite) {
      throw new EngineError(
        "invite-code-invalid",
        "Paste the invite code again, then check where it leads.",
      );
    }
    this.checkedInvite = null;
    const register = emptyRegister({
      id: "reg-tour",
      name: INVITED_REGISTER,
      folder,
      me: { id: "mem-mia-tour", name: "Mia" },
      isOwner: false,
      storage: { provider: "google", name: "register-alex-q2v8", host: null },
    });
    register.projects.push(
      project(
        "Catalogue Layout",
        [
          version(1, ALEX, hoursAgo(50), "Cover and the first spreads", {
            "Spring Catalogue.indd": file(4_800_000, "a"),
            "Images/Cover.jpg": file(31_000_000, "a"),
          }),
        ],
        "none",
      ),
      project(
        "Tour Jingle",
        history([
          [
            ALEX,
            daysAgo(30),
            "Jingle for the tour videos",
            {
              "Tour Jingle.als": file(1_900_000, "1"),
              "Samples/Recorded/Whistle.wav": file(6_200_000, "1"),
              "Samples/Imported/Shaker loop.wav": file(3_100_000, "1"),
            },
          ],
          [
            ALEX,
            daysAgo(2),
            "Shorter ending",
            {
              "Tour Jingle.als": file(2_000_000, "2"),
              "Samples/Recorded/Claps.wav": file(4_400_000, "2"),
            },
          ],
        ]),
        "none",
        {
          existing: new Map([
            ["Tour Jingle.als", file(2_100_000, "mia")],
            ["Samples/Recorded/Whistle.wav", file(6_200_000, "1")],
            ["Samples/Imported/Shaker loop.wav", file(3_100_000, "1")],
            ["Samples/Recorded/Hum take 3.wav", file(12_800_000, "mia")],
          ]),
        },
      ),
      project(
        "Press Photos",
        [
          version(1, ALEX, daysAgo(9), "Photos for the press kit", {
            "Band on the pier.jpg": file(9_200_000, "a"),
            "Rehearsal room.jpg": file(7_600_000, "a"),
          }),
        ],
        "none",
        {
          existing: new Map([
            ["Holiday 2025/Beach.jpg", file(4_100_000, "mine")],
            ["Holiday 2025/Harbour.jpg", file(3_900_000, "mine")],
          ]),
        },
      ),
    );
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return register.info;
  }

  async joinAgain(folder: string): Promise<RegisterInfo> {
    await this.wait(600);
    if (!this.checkedInvite) {
      throw new EngineError(
        "invite-code-invalid",
        "Paste the new invite code again, then check where it leads.",
      );
    }
    this.checkedInvite = null;
    this.unavailable = this.unavailable.filter((entry) => entry.folder !== folder);
    this.registers = this.registers.filter((r) => r.info.folder !== folder);
    const register = emptyRegister({
      id: "reg-tour",
      name: INVITED_REGISTER,
      folder,
      me: { id: this.id("mem"), name: "Mia" },
      isOwner: false,
      storage: { provider: "google", name: "register-alex-q2v8", host: null },
    });
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return register.info;
  }

  async locateRegister(oldFolder: string, folder: string): Promise<RegisterInfo> {
    await this.wait(200);
    this.unavailable = this.unavailable.filter((entry) => entry.folder !== oldFolder);
    const register = emptyRegister({
      id: this.id("reg"),
      name: "Studio Archive",
      folder,
      me: ME,
      isOwner: true,
      storage: { provider: "google", name: "register-mia-archive", host: null },
    });
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return register.info;
  }

  forgetRegister(folder: string): Promise<void> {
    this.unavailable = this.unavailable.filter((entry) => entry.folder !== folder);
    this.emit({ type: "registers-changed" });
    return this.settle(undefined);
  }

  showInFileManager(): Promise<void> {
    return this.settle(undefined);
  }

  listProjects(registerId: string): Promise<ProjectList> {
    const register = this.register(registerId);
    return this.settle({
      projects: register.projects.map((p) => projectSummary(register, p)),
      unreadable: register.unreadable,
      adding: register.adding.map((a) => addingProject(register, a)),
    });
  }

  async getProject(registerId: string, projectId: string): Promise<ProjectDetail> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const unreadable = new Set(p.unreadable);
    const versions = [...p.versions]
      .reverse()
      .filter((v) => !unreadable.has(v.number))
      .map((v) => versionInfo(p, v));
    const unreadableVersions = [...unreadable].map((number) => ({
      number,
      publishedAt: p.versions[number - 1]?.createdAt ?? now(),
      reason: "it was shared by a newer version of Register",
    }));
    const seen = p.folderMissing || p.returned ? null : p.local;
    const localFileChanges = seen ? diff(versionFiles(p, seen.base), seen.files) : [];
    return this.settle({
      ...projectSummary(register, p),
      versions,
      unreadableVersions,
      localFileChanges,
      problems: seen ? problems(seen.files) : [],
    });
  }

  listNewFolders(registerId: string): Promise<NewFolder[]> {
    return this.settle(newFolders(this.register(registerId)));
  }

  listFoldersFor(registerId: string, projectId: string): Promise<NewFolder[]> {
    const folders = newFolders(this.register(registerId));
    const holding = (folder: NewFolder) => (folder.missingProjectId === projectId ? 0 : 1);
    return this.settle([...folders].sort((a, b) => holding(a) - holding(b)));
  }

  /** "Ferry Documentary" was renamed "Ferry Documentary (my edit)" in the register folder. */
  private keepStudioAtAmazon() {
    const studio = this.registers[0];
    if (!studio) return;
    studio.info.storage = { provider: "amazon", name: "register-hl4k3x9q2mzb", host: null };
    studio.ownerDevices = [
      { id: "o-k3x9q2mzab", name: COMPUTER_NAME, added: daysAgo(214), thisComputer: true },
      { id: "o-7tq4w8n2cd", name: "Studio iMac", added: daysAgo(38), thisComputer: false },
    ];
  }

  private renameAFolder() {
    const studio = this.registers[0];
    const p = studio?.projects.find((project) => project.name === "Ferry Documentary");
    if (!studio || !p?.local) return;
    p.folderMissing = true;
    const files = new Map(p.local.files);
    files.set("Notes for the edit.txt", file(6_000, "notes"));
    studio.newFolders.unshift({
      name: "Ferry Documentary (my edit)",
      fileCount: files.size,
      sizeBytes: [...files.values()].reduce((total, f) => total + f.size, 0),
      files,
    });
  }

  /** "Northern Lights" was missing and came back as an older copy with an edited project file,
   * a note of its own and without the latest version's newest file. */
  private returnAFolder() {
    const p = this.registers[0]?.projects.find((project) => project.name === "Northern Lights");
    if (!p?.local) return;
    const files = new Map(p.local.files);
    const paths = [...files.keys()].sort();
    const edited = paths.find((path) => /\.(als|indd|prproj)$/.test(path)) ?? paths[0];
    const lacking = paths.filter((path) => path !== edited).at(-1);
    if (edited) files.set(edited, file((files.get(edited)?.size ?? 0) + 40_000, "copy"));
    if (lacking) files.delete(lacking);
    files.set("Notes from the trip.txt", file(4_000, "copy"));
    p.returned = files;
  }

  previewAddProject(registerId: string, folderName: string): Promise<SharePreview> {
    const folder = this.newFolder(registerId, folderName);
    const changes = diff(new Map(), folder.files);
    return this.settle({
      nextVersion: 1,
      changes,
      uploadBytes: sum(changes),
      problems: problems(folder.files),
      warnings: folder.warnings ?? [],
      liveSets: liveSets(folder.files),
    });
  }

  startAdd(registerId: string, folderName: string, message: string): Promise<AddingProject> {
    const register = this.register(registerId);
    const folder = this.newFolder(registerId, folderName);
    const adding: MockAdding = {
      id: this.id("prj"),
      message,
      folder,
      stored: 0,
      cancelled: false,
    };
    register.adding.push(adding);
    register.newFolders = register.newFolders.filter((f) => f !== folder);
    this.changed(registerId);
    return this.settle(addingProject(register, adding));
  }

  async continueAdd(
    registerId: string,
    projectId: string,
    onProgress: OnProgress,
  ): Promise<ProjectSummary> {
    const register = this.register(registerId);
    const adding = register.adding.find((a) => a.id === projectId);
    if (!adding) throw new EngineError("project-not-found", "This project isn’t being added.");
    onProgress({ phase: "waiting", doneBytes: 0, totalBytes: 0, doneFiles: 0, totalFiles: 0 });
    const before = this.addTurn;
    let done = () => {};
    this.addTurn = new Promise<void>((resolve) => (done = resolve));
    try {
      await before;
      await this.upload(adding, onProgress);
    } finally {
      done();
    }
    const files = adding.folder.files;
    if (problems(files).length > 0) {
      throw new EngineError("blocked-by-files", "Some files need your attention first.");
    }
    const p: MockProject = {
      id: adding.id,
      name: adding.folder.name,
      versions: [
        {
          number: 1,
          author: register.info.me,
          createdAt: now(),
          message: adding.message,
          deleted: false,
          files: new Map(files),
        },
      ],
      local: { base: 1, files: new Map(files) },
      activity: [],
    };
    register.projects.push(p);
    register.adding = register.adding.filter((a) => a !== adding);
    this.changed(registerId);
    return projectSummary(register, p);
  }

  cancelAdd(registerId: string, projectId: string): Promise<boolean> {
    const register = this.register(registerId);
    const adding = register.adding.find((a) => a.id === projectId);
    if (!adding) return this.settle(!register.projects.some((p) => p.id === projectId));
    adding.cancelled = true;
    register.adding = register.adding.filter((a) => a !== adding);
    register.newFolders.push(adding.folder);
    register.newFolders.sort((a, b) => a.name.localeCompare(b.name));
    this.changed(registerId);
    return this.settle(true);
  }

  /** Sends about 6 MB a second, so progress, waiting and cancelling can be watched. */
  private async upload(adding: MockAdding, onProgress: OnProgress) {
    const cancelled = () => {
      if (adding.cancelled) throw new EngineError("cancelled", "Sharing this project was stopped.");
    };
    cancelled();
    const totalBytes = adding.folder.sizeBytes;
    const totalFiles = adding.folder.fileCount;
    const report = (phase: Progress["phase"], doneBytes: number) => {
      const doneFiles = Math.min(totalFiles, Math.floor((totalFiles * doneBytes) / totalBytes));
      onProgress({ phase, doneBytes, totalBytes, doneFiles, totalFiles });
    };
    report("preparing", 0);
    await this.wait(800);
    let done = adding.stored;
    report("uploading", done);
    while (done < totalBytes) {
      await this.wait(250);
      cancelled();
      done = this.delayScale === 0 ? totalBytes : Math.min(totalBytes, done + 1_500_000);
      if (adding.folder.dropsConnection && done > totalBytes * 0.4) {
        adding.folder.dropsConnection = false;
        adding.stored = done;
        throw new EngineError(
          "offline",
          "Register can’t reach the online storage. Check the internet connection and try again.",
        );
      }
      report("uploading", done);
    }
    report("finishing", totalBytes);
    await this.wait(400);
    cancelled();
  }

  async download(registerId: string, projectId: string, onProgress: OnProgress): Promise<Applied> {
    const p = this.project(registerId, projectId);
    const latest = latestVersion(p);
    await this.transfer("downloading", diff(new Map(), latest.files), onProgress);
    p.local = { base: latest.number, files: new Map(latest.files) };
    p.folderMissing = false;
    this.changed(registerId);
    return { version: latest.number, backup: null };
  }

  async compareFolder(
    registerId: string,
    projectId: string,
    folder: string | null,
    onProgress: OnProgress,
  ): Promise<FolderComparison> {
    const p = this.project(registerId, projectId);
    const existing = this.comparedFiles(registerId, p, folder);
    if (!existing) {
      throw new EngineError("folder-not-found", `There’s no folder “${p.name}” to compare.`);
    }
    this.stopComparing.delete(projectId);
    const files = [...existing.values()];
    const totalBytes = files.reduce((all, f) => all + f.size, 0);
    const totalFiles = files.length;
    onProgress({ phase: "preparing", doneBytes: 0, totalBytes, doneFiles: 0, totalFiles });
    await this.wait(300);
    const steps = this.delayScale === 0 ? 1 : 40;
    for (let step = 1; step <= steps; step++) {
      if (this.stopComparing.delete(projectId)) {
        throw new EngineError("cancelled", "This was stopped before anything changed.");
      }
      const doneBytes = Math.round((totalBytes * step) / steps);
      const doneFiles = Math.round((totalFiles * step) / steps);
      onProgress({ phase: "reading", doneBytes, totalBytes, doneFiles, totalFiles });
      await this.wait(120);
    }
    const me = this.register(registerId).info.me;
    const comparison = folderPlan(p, existing, {}, null, folder, me).comparison;
    if (comparison.folderReturned && p.local && diff(p.local.files, existing).length === 0) {
      this.connect(registerId, p, folder);
      return { ...comparison, reconnected: true };
    }
    return comparison;
  }

  /** The files of the folder a comparison of `p` reads, if there is one. */
  private comparedFiles(registerId: string, p: MockProject, folder: string | null) {
    if (folder !== null) {
      if (!p.folderMissing) return undefined;
      return this.register(registerId).newFolders.find((f) => f.name === folder)?.files;
    }
    return p.local && !p.returned ? undefined : (p.returned ?? p.existing);
  }

  /** Makes the folder that came back, or `folder`, the project's folder again. */
  private connect(registerId: string, p: MockProject, folder: string | null) {
    const register = this.register(registerId);
    p.returned = undefined;
    if (folder !== null) {
      p.folderMissing = false;
      p.folderName = folder;
      register.newFolders = register.newFolders.filter((f) => f.name !== folder);
    }
    this.changed(registerId);
  }

  cancelCompare(_registerId: string, projectId: string): Promise<void> {
    this.stopComparing.add(projectId);
    return this.settle(undefined);
  }

  async useFolder(
    registerId: string,
    projectId: string,
    targetVersion: number,
    shown: string,
    choices: Record<string, ConflictChoice>,
    answer: AbsentAnswer | null,
    folder: string | null,
    onProgress: OnProgress,
  ): Promise<Applied> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const existing = this.comparedFiles(registerId, p, folder);
    if (!existing) {
      throw new EngineError("already-downloaded", "This project is already on this computer.");
    }
    const absent = answer?.choice ?? null;
    const plan = folderPlan(p, existing, choices, absent, folder, register.info.me);
    if (plan.comparison.shown !== shown) {
      throw new EngineError(
        "changed-since-compared",
        `The folder “${plan.comparison.folder}” changed after it was compared. Compare it again.`,
      );
    }
    const lacking = plan.comparison.onlyShared.map((f) => f.path).join("\n");
    if (answer && plan.comparison.folderReturned && answer.files.join("\n") !== lacking) {
      throw new EngineError(
        "absent-files-changed",
        "The files missing from the folder changed since it was compared. Compare it again.",
      );
    }
    if (plan.comparison.folderReturned && plan.comparison.onlyShared.length > 0 && !absent) {
      throw new EngineError(
        "absent-files-not-chosen",
        "Choose whether the files missing from the folder come back or stay removed.",
      );
    }
    await this.transfer("downloading", plan.written, onProgress);
    p.local = { base: targetVersion, files: plan.result };
    p.existing = undefined;
    this.connect(registerId, p, folder);
    const backup = this.backup(register, p, plan.backedUp);
    this.changed(registerId);
    return { version: targetVersion, backup };
  }

  previewShare(registerId: string, projectId: string): Promise<SharePreview> {
    const p = this.project(registerId, projectId);
    const local = requireLocal(p);
    const changes = diff(versionFiles(p, local.base), local.files);
    return this.settle({
      nextVersion: latestVersion(p).number + 1,
      changes,
      uploadBytes: sum(changes.filter((c) => c.kind !== "removed")),
      problems: problems(local.files),
      warnings: p.warnings ?? [],
      liveSets: liveSets(local.files),
    });
  }

  async share(
    registerId: string,
    projectId: string,
    message: string,
    onProgress: OnProgress,
  ): Promise<VersionInfo> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const local = requireLocal(p);
    if (local.base !== latestVersion(p).number) {
      throw new EngineError(
        "newer-version-exists",
        "Someone shared a newer version first. Get it, then try again.",
      );
    }
    if (problems(local.files).length > 0) {
      throw new EngineError("blocked-by-files", "Some files need your attention first.");
    }
    const changes = diff(versionFiles(p, local.base), local.files);
    await this.transfer("uploading", changes, onProgress);
    if (p.loseNextShareTo) {
      const winner = p.loseNextShareTo;
      p.loseNextShareTo = undefined;
      const files = new Map(latestVersion(p).files);
      files.set("Footage/Ferry deck.mov", file(184_000_000, "race"));
      p.versions.push(
        version(p.versions.length + 1, winner, minutesAgo(1), "Shots from the ferry deck", files),
      );
      this.changed(registerId);
      throw new EngineError(
        "newer-version-exists",
        "Someone shared a newer version first. Get it, then try again.",
      );
    }
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      deleted: false,
      files: new Map(local.files),
    };
    p.versions.push(record);
    local.base = record.number;
    this.changed(registerId);
    return versionInfo(p, record);
  }

  previewUpdate(
    registerId: string,
    projectId: string,
    choices: Record<string, ConflictChoice>,
  ): Promise<ChangePreview> {
    const p = this.project(registerId, projectId);
    return this.settle(
      updatePlan(p, latestVersion(p).number, choices, this.register(registerId).info.me).preview,
    );
  }

  async update(
    registerId: string,
    projectId: string,
    targetVersion: number,
    choices: Record<string, ConflictChoice>,
    onProgress: OnProgress,
  ): Promise<Applied> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const plan = updatePlan(p, targetVersion, choices, register.info.me);
    await this.transfer(
      "downloading",
      plan.preview.changes.filter((c) => c.kind !== "removed"),
      onProgress,
    );
    p.local = { base: targetVersion, files: plan.result };
    const backup = this.backup(register, p, plan.preview.backedUp);
    this.changed(registerId);
    return { version: targetVersion, backup };
  }

  previewRestore(registerId: string, projectId: string, number: number): Promise<ChangePreview> {
    const p = this.project(registerId, projectId);
    return this.settle(restorePreview(p, number));
  }

  async restore(
    registerId: string,
    projectId: string,
    number: number,
    message: string,
    onProgress: OnProgress,
  ): Promise<Restored> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const preview = restorePreview(p, number);
    await this.transfer(
      "downloading",
      preview.changes.filter((c) => c.kind !== "removed"),
      onProgress,
    );
    const backup = this.backup(register, p, preview.backedUp);
    const files = new Map(versionFiles(p, number));
    if (!preview.publishes) {
      const latest = latestVersion(p);
      p.local = { base: latest.number, files };
      this.changed(registerId);
      return { version: versionInfo(p, latest), published: false, backup };
    }
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      restoredFrom: number,
      deleted: false,
      files,
    };
    p.versions.push(record);
    p.local = { base: record.number, files: new Map(files) };
    this.changed(registerId);
    return { version: versionInfo(p, record), published: true, backup };
  }

  async freeUpSpace(
    registerId: string,
    projectId: string,
    discardUnshared: boolean,
  ): Promise<BackupInfo | null> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const local = requireLocal(p);
    const unshared = diff(versionFiles(p, local.base), local.files).filter(
      (c) => c.kind !== "removed",
    );
    if (unshared.length > 0 && !discardUnshared) {
      throw new EngineError(
        "unshared-changes",
        "This project has changes nobody else has yet. Share them first, or choose to set them aside.",
      );
    }
    const backup = this.backup(
      register,
      p,
      unshared.map((c) => c.path),
    );
    p.local = null;
    this.changed(registerId);
    return backup;
  }

  async moveToTrash(registerId: string, projectId: string, message: string): Promise<VersionInfo> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      deleted: true,
      trashDays: register.trashDays,
      files: new Map(),
    };
    p.versions.push(record);
    this.changed(registerId);
    return versionInfo(p, record);
  }

  async putBack(registerId: string, projectId: string, message: string): Promise<VersionInfo> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const lastKept = [...p.versions].reverse().find((v) => !v.deleted);
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      restoredFrom: lastKept?.number,
      deleted: false,
      files: new Map(lastKept?.files),
    };
    p.versions.push(record);
    if (p.local && diff(p.local.files, record.files).length === 0) p.local.base = record.number;
    this.changed(registerId);
    return versionInfo(p, record);
  }

  listLeftOver(registerId: string): Promise<LeftOver> {
    const register = this.register(registerId);
    return this.settle({
      backupsFolder: `${register.info.folder}/.register/backups`,
      backups: register.backups,
      staged: register.staged,
    });
  }

  async removeBackup(registerId: string, id: string): Promise<void> {
    await this.wait(200);
    const register = this.register(registerId);
    register.backups = register.backups.filter((b) => b.id !== id);
    this.changed(registerId);
  }

  async removeStaged(registerId: string, projectId: string): Promise<void> {
    await this.wait(200);
    const register = this.register(registerId);
    register.staged = register.staged.filter((s) => s.project !== projectId);
    this.changed(registerId);
  }

  listMembers(registerId: string): Promise<Member[]> {
    return this.settle(this.owned(registerId).members);
  }

  async ownerDevices(registerId: string): Promise<OwnerDevices> {
    await this.wait(300);
    const register = this.owned(registerId);
    if (!register.ownerDevices) {
      throw new EngineError(
        "owner-devices-unsupported",
        "This kind of online storage can’t show or end your computers as owner yet.",
      );
    }
    return structuredClone({
      devices: register.ownerDevices,
      endingTakesEffect: "within-a-minute",
    });
  }

  async endOwnerDevice(registerId: string, device: string): Promise<Ended> {
    await this.wait(500);
    const register = this.owned(registerId);
    const ended = register.ownerDevices?.find((d) => d.id === device);
    if (!register.ownerDevices || !ended) {
      throw new EngineError(
        "unknown-device",
        "That computer no longer has owner access. Look at the list again.",
      );
    }
    register.ownerDevices = register.ownerDevices.filter((d) => d !== ended);
    if (!ended.thisComputer) return "another-computer";
    this.registers = this.registers.filter((r) => r !== register);
    this.unavailable.push({
      state: "unavailable",
      folder: register.info.folder,
      reason: "owner-access-lost",
      message:
        "This computer no longer has your owner access to this register. Replace it with a new setup code; your files and members stay as they are.",
    });
    this.emit({ type: "registers-changed" });
    return "this-computer";
  }

  async invite(registerId: string, name: string, withPassphrase: boolean): Promise<InviteMade> {
    await this.wait(700);
    const register = this.owned(registerId);
    this.created = null;
    const trimmed = name.trim();
    if (!trimmed || trimmed.length > 100) {
      throw new EngineError(
        "invalid-name",
        "Names can’t be empty or very long. Choose another name.",
      );
    }
    register.members.push({ id: this.id("mem"), name: trimmed });
    this.created = {
      member: trimmed,
      passphrase: withPassphrase ? mockPassphrase() : null,
      codeLength: 3012,
    };
    return structuredClone(this.created);
  }

  copyInvite(): Promise<void> {
    if (!this.created) return Promise.reject(inviteGone());
    return this.settle(undefined);
  }

  saveInvite(): Promise<string | null> {
    if (!this.created) return Promise.reject(inviteGone());
    return this.settle(`/Users/mia/Downloads/Invite for ${this.created.member}.txt`);
  }

  forgetCreatedInvite(): Promise<void> {
    this.created = null;
    return this.settle(undefined);
  }

  async removeAccess(registerId: string, member: string): Promise<void> {
    await this.wait(500);
    const register = this.owned(registerId);
    register.members = register.members.filter((m) => m.id !== member);
  }

  trashRetention(registerId: string): Promise<TrashRetention> {
    const days = this.register(registerId).trashDays;
    return this.settle(days === null ? "never" : { days });
  }

  async setTrashRetention(registerId: string, retention: TrashRetention): Promise<TrashRetention> {
    await this.wait(300);
    this.owned(registerId).trashDays = retention === "never" ? null : retention.days;
    this.changed(registerId);
    return retention;
  }

  storageUsage(registerId: string): Promise<StorageUsage> {
    const register = this.register(registerId);
    const projects = register.projects
      .map((p) => ({
        id: p.id,
        name: p.name,
        inTrash: latestVersion(p).deleted,
        versions: p.versions.length,
        sizeBytes: storedBytes(p),
      }))
      .sort((a, b) => a.name.localeCompare(b.name));
    return this.settle({
      projects,
      totalBytes: projects.reduce((total, p) => total + p.sizeBytes, 0),
    });
  }

  previewErase(registerId: string, projectId: string): Promise<ErasePreview> {
    const p = this.project(registerId, projectId);
    if (!latestVersion(p).deleted) {
      return Promise.reject(
        new EngineError("not-in-trash", "Someone already put this project back."),
      );
    }
    return this.settle({
      project: p.id,
      name: p.name,
      versions: p.versions.length,
      freesBytes: storedBytes(p),
    });
  }

  async erase(registerId: string, projectId: string): Promise<ErasePreview> {
    const preview = await this.previewErase(registerId, projectId);
    await this.wait(800);
    const register = this.owned(registerId);
    register.projects = register.projects.filter((p) => p.id !== projectId);
    this.changed(registerId);
    return preview;
  }

  checkForUpdate(): Promise<UpdateCheck> {
    return this.settle(
      this.newerVersion
        ? {
            state: "available",
            version: this.newerVersion,
            notes: "Faster downloads of large projects.",
          }
        : { state: "up-to-date" },
    );
  }

  /** The real app restarts into the new version; the mock only takes the time. */
  async installUpdate(): Promise<undefined> {
    await this.wait(1500);
    return undefined;
  }

  notificationSettings(): Promise<NotificationSettings> {
    return this.settle(this.notifications);
  }

  setNotifications(enabled: boolean): Promise<NotificationSettings> {
    this.notifications = { ...this.notifications, enabled };
    return this.settle(this.notifications);
  }

  subscribe(listener: (event: EngineEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Sends what a register's background monitor would, for tests. */
  report(event: EngineEvent) {
    this.emit(event);
  }

  /** You start changing a project Sam is changing, then Alex and Sam share new versions. */
  private simulateOthers() {
    const studio = this.registers[0];
    if (!studio) return;
    const named = (name: string) => studio.projects.find((p) => p.name === name);
    setTimeout(() => {
      const midnight = named("Midnight Drive");
      if (!midnight?.local) return;
      midnight.local.files.set("Midnight Drive.als", file(2_300_000, "mine"));
      const project = midnight.id;
      const others = structuredClone(midnight.activity);
      this.emit({
        type: "activity",
        register: studio.info.id,
        update: { type: "local-changes", project, hasChanges: true, others },
      });
      this.emit({
        type: "notice",
        register: studio.info.id,
        notice: { kind: "both-changing", project, name: midnight.name, others },
      });
    }, 1500 * this.delayScale);
    setTimeout(() => {
      const shared: SharedVersion[] = [];
      for (const [name, author, message] of [
        ["Northern Lights", ALEX, "Warmer pads in the chorus"],
        ["Velvet Hour", SAM, ""],
      ] as const) {
        const p = named(name);
        if (!p) continue;
        const latest = latestVersion(p);
        const files = new Map(latest.files);
        files.set(`${name}.als`, file(1_200_000, `${author.id}-${latest.number + 1}`));
        p.versions.push(version(latest.number + 1, author, now(), message, files));
        shared.push({
          project: p.id,
          name,
          number: latest.number + 1,
          author,
          message,
          deleted: false,
        });
      }
      const local = (id: string) => studio.projects.find((p) => p.id === id)?.local?.base ?? 0;
      this.emit({
        type: "activity",
        register: studio.info.id,
        update: {
          type: "polled",
          latestChanged: shared.map((v) => ({ project: v.project, latest: v.number })),
          newerVersions: shared.map((v) => ({
            project: v.project,
            localVersion: local(v.project),
            latest: v.number,
          })),
          activityChanged: [],
        },
      });
      this.emit({
        type: "notice",
        register: studio.info.id,
        notice: { kind: "new-versions", versions: shared },
      });
    }, 4000 * this.delayScale);
  }

  private backup(register: MockRegister, p: MockProject, paths: string[]): BackupInfo | null {
    if (paths.length === 0 || !p.local) return null;
    const createdAt = now();
    const id = createdAt.replaceAll(":", "-");
    const backup: BackupInfo = {
      id,
      createdAt,
      folder: `${register.info.folder}/.register/backups/${id}`,
      files: paths.map((path) => `${p.name}/${path}`),
      sizeBytes: paths.reduce((total, path) => total + (p.local?.files.get(path)?.size ?? 0), 0),
    };
    register.backups.push(backup);
    return backup;
  }

  private register(id: string): MockRegister {
    const register = this.registers.find((r) => r.info.id === id);
    if (!register) throw new EngineError("register-not-open", "This register isn’t open.");
    return register;
  }

  private owned(id: string): MockRegister {
    const register = this.register(id);
    if (!register.info.isOwner) {
      throw new EngineError("not-owner", "Only the owner of the register can do this.");
    }
    return register;
  }

  private project(registerId: string, projectId: string): MockProject {
    const p = this.register(registerId).projects.find((candidate) => candidate.id === projectId);
    if (!p)
      throw new EngineError("project-not-found", "This project isn’t in the register anymore.");
    return p;
  }

  private newFolder(registerId: string, name: string) {
    const folder = this.register(registerId).newFolders.find((f) => f.name === name);
    if (!folder) throw new EngineError("folder-not-found", "That folder is no longer there.");
    return folder;
  }

  private changed(registerId: string) {
    this.emit({ type: "projects-changed", register: registerId });
  }

  private emit(event: EngineEvent) {
    for (const listener of this.listeners) listener(event);
  }

  private id(prefix: string) {
    return `${prefix}-new-${this.nextId++}`;
  }

  private settle<T>(value: T): Promise<T> {
    return new Promise((resolve) => {
      setTimeout(() => {
        resolve(structuredClone(value));
      }, 60 * this.delayScale);
    });
  }

  private wait(ms: number) {
    return new Promise<void>((resolve) => setTimeout(resolve, ms * this.delayScale));
  }

  private async transfer(
    phase: "uploading" | "downloading",
    files: FileChange[],
    onProgress: OnProgress,
  ) {
    const totalBytes = sum(files);
    const totalFiles = files.length;
    onProgress({ phase: "preparing", doneBytes: 0, totalBytes, doneFiles: 0, totalFiles });
    await this.wait(500);
    const steps = this.delayScale === 0 ? 1 : 30;
    for (let step = 1; step <= steps; step++) {
      const doneBytes = Math.round((totalBytes * step) / steps);
      let doneFiles = 0;
      let running = 0;
      for (const f of files) {
        running += f.sizeBytes;
        if (running <= doneBytes) doneFiles++;
      }
      onProgress({ phase, doneBytes, totalBytes, doneFiles, totalFiles });
      await this.wait(Math.min(250, 40 + totalBytes / 2e7));
    }
    onProgress({
      phase: "finishing",
      doneBytes: totalBytes,
      totalBytes,
      doneFiles: totalFiles,
      totalFiles,
    });
    await this.wait(400);
  }
}

function emptyRegister(info: RegisterInfo): MockRegister {
  return {
    info,
    projects: [],
    unreadable: [],
    newFolders: [],
    adding: [],
    backups: [],
    staged: [],
    members: [],
    trashDays: 30,
  };
}

function inviteGone() {
  return new EngineError(
    "invite-gone",
    "This invite is no longer here. Make a new one from the list of people.",
  );
}

function mockPassphrase() {
  const alphabet = "abcdefghjkmnpqrstuvwxyz23456789";
  const group = () =>
    Array.from({ length: 4 }, () => alphabet[Math.floor(Math.random() * alphabet.length)]).join("");
  return [group(), group(), group(), group()].join("-");
}

function erasedOn(marker: VersionRecord): string | null {
  const days = marker.trashDays === undefined ? 30 : marker.trashDays;
  if (days === null) return null;
  return new Date(Date.parse(marker.createdAt) + days * 86_400_000).toISOString();
}

/** Distinct content across all versions, as the online storage keeps it. */
function storedBytes(p: MockProject): number {
  const seen = new Map<string, number>();
  for (const v of p.versions) {
    for (const [path, f] of v.files) seen.set(`${path}\u0000${f.content}`, f.size);
  }
  return [...seen.values()].reduce((total, size) => total + size, 0);
}

function latestVersion(p: MockProject): VersionRecord {
  const latest = p.versions.at(-1);
  if (!latest) throw new EngineError("unknown", "This project has no versions.");
  return latest;
}

function newFolders(register: MockRegister): NewFolder[] {
  const missing = register.projects.filter((p) => p.folderMissing && p.local);
  return register.newFolders.map(({ name, fileCount, sizeBytes, files }) => {
    const project = missing.find((p) => {
      const recorded = versionFiles(p, p.local?.base ?? 0);
      return recorded.size > 0 && [...recorded.keys()].every((path) => files.has(path));
    });
    return {
      name,
      fileCount,
      sizeBytes,
      missingProject: project?.name ?? null,
      missingProjectId: project?.id ?? null,
    };
  });
}

function versionFiles(p: MockProject, number: number): Files {
  return p.versions.find((v) => v.number === number)?.files ?? new Map<string, FileState>();
}

function requireLocal(p: MockProject) {
  if (!p.local) {
    throw new EngineError(
      "not-downloaded",
      "This project isn’t on this computer. Download it first.",
    );
  }
  return p.local;
}

function statusOf(p: MockProject): ProjectStatus {
  if (latestVersion(p).deleted) return "in-trash";
  if (!p.local) return "not-downloaded";
  if (p.folderMissing) return "folder-missing";
  if (p.returned) return "folder-returned";
  const changed = diff(versionFiles(p, p.local.base), p.local.files).length > 0;
  const behind = p.local.base < latestVersion(p).number;
  if (changed && behind) return "local-changes-and-update";
  if (changed) return "local-changes";
  if (behind) return "update-available";
  return "up-to-date";
}

function projectSummary(register: MockRegister, p: MockProject): ProjectSummary {
  const latest = latestVersion(p);
  const status = statusOf(p);
  const changes =
    p.local && !p.folderMissing && !p.returned
      ? diff(versionFiles(p, p.local.base), p.local.files)
      : [];
  return {
    id: p.id,
    name: p.name,
    status,
    latest: versionInfo(p, latest),
    localVersion: p.local?.base ?? null,
    localChanges: changes.length > 0 ? counts(changes) : null,
    trashedAt: latest.deleted ? latest.createdAt : null,
    erasedOn: latest.deleted ? erasedOn(latest) : null,
    folder: p.local ? `${register.info.folder}/${p.folderName ?? p.name}` : null,
    link: null,
    existingFolder: !p.local && !latest.deleted && (p.existing?.size ?? 0) > 0,
    activity: p.activity,
  };
}

/** A Live set and `count - 1` samples adding up to `bytes`. */
function sized(name: string, count: number, bytes: number, content: string): Files {
  const files: Files = new Map([[`${name}.als`, file(2_000_000, content)]]);
  for (let index = 1; index < count; index++) {
    files.set(
      `Samples/Take ${index}.wav`,
      file(Math.round((bytes - 2_000_000) / (count - 1)), content),
    );
  }
  return files;
}

function addingProject(register: MockRegister, adding: MockAdding): AddingProject {
  return {
    id: adding.id,
    name: adding.folder.name,
    folder: `${register.info.folder}/${adding.folder.name}`,
    message: adding.message,
  };
}

function versionInfo(p: MockProject, v: VersionRecord): VersionInfo {
  return {
    number: v.number,
    author: v.author,
    createdAt: v.createdAt,
    publishedAt: v.createdAt,
    message: v.message,
    restoredFrom: v.restoredFrom ?? null,
    deleted: v.deleted,
    changes: counts(diff(versionFiles(p, v.number - 1), v.files)),
    sizeBytes: [...v.files.values()].reduce((total, f) => total + f.size, 0),
  };
}

function diff(from: Files, to: Files): FileChange[] {
  const changes: FileChange[] = [];
  for (const [path, f] of to) {
    const before = from.get(path);
    if (!before) changes.push({ path, kind: "added", sizeBytes: f.size });
    else if (before.content !== f.content)
      changes.push({ path, kind: "changed", sizeBytes: f.size });
  }
  for (const [path, f] of from) {
    if (!to.has(path)) changes.push({ path, kind: "removed", sizeBytes: f.size });
  }
  return changes.sort((a, b) => a.path.localeCompare(b.path));
}

function counts(changes: FileChange[]): ChangeCounts {
  return {
    added: changes.filter((c) => c.kind === "added").length,
    changed: changes.filter((c) => c.kind === "changed").length,
    removed: changes.filter((c) => c.kind === "removed").length,
  };
}

function sum(changes: FileChange[]) {
  return changes.reduce((total, c) => total + c.sizeBytes, 0);
}

function same(a: FileState | undefined, b: FileState | undefined) {
  return a?.content === b?.content;
}

function liveSets(files: Files): LiveSetInfo[] {
  return [...files.keys()]
    .filter((path) => path.endsWith(".als"))
    .map((path) => ({ path, savedWith: { major: 12, minor: 1, patch: 5 } }));
}

function resolveConflict(
  path: string,
  mineModifiedAt: string | null,
  target: VersionRecord,
  me: Member,
  taken: Set<string>,
  choice: ConflictChoice = "keep-both",
) {
  const mine = mineModifiedAt !== null;
  const theirs = target.files.get(path);
  const conflict: Conflict = {
    path,
    theirs: target.author,
    mineModifiedAt,
    theirsSizeBytes: theirs?.size ?? null,
    choice,
    copy: choice === "keep-both" && mine && theirs ? freeConflictName(path, me.name, taken) : null,
  };
  return {
    conflict,
    take: choice === "take-theirs" || (choice === "keep-both" && theirs !== undefined),
    backup: choice === "take-theirs" && mine,
  };
}

/** The per-path rules for Update in docs/architecture.md. */
function updatePlan(
  p: MockProject,
  target: number,
  choices: Record<string, ConflictChoice>,
  me: Member,
) {
  const local = requireLocal(p);
  const base = versionFiles(p, local.base);
  const targetVersion = p.versions.find((v) => v.number === target) ?? latestVersion(p);
  const remote = targetVersion.files;
  const result: Files = new Map(local.files);
  const preview: ChangePreview = {
    targetVersion: targetVersion.number,
    changes: [],
    backedUp: [],
    keptLocal: [],
    conflicts: [],
    downloadBytes: 0,
    publishes: false,
  };
  const paths = new Set([...base.keys(), ...local.files.keys(), ...remote.keys()]);
  const taken = new Set([...paths].map((path) => path.toLowerCase()));
  for (const path of [...paths].sort()) {
    const b = base.get(path);
    const l = local.files.get(path);
    const r = remote.get(path);
    if (same(l, r)) continue;
    if (same(l, b)) {
      applyRemote(path, l, r, result, preview);
    } else if (same(r, b)) {
      preview.keptLocal.push(path);
    } else {
      const { conflict, take, backup } = resolveConflict(
        path,
        l ? minutesAgo(35) : null,
        targetVersion,
        me,
        taken,
        choices[path],
      );
      preview.conflicts.push(conflict);
      if (conflict.copy && l) result.set(conflict.copy, l);
      if (backup) preview.backedUp.push(path);
      if (take) applyRemote(path, l, r, result, preview);
    }
  }
  return { preview, result };
}

function startFolderComparison(p: MockProject, existing: Files, folder: string | null) {
  const returned = Boolean((p.returned || folder !== null) && p.local);
  const target =
    (returned && p.versions.find((v) => v.number === p.local?.base)) || latestVersion(p);
  const here = new Set([...existing.values()].map((f) => f.content));
  const local = [...existing].sort();
  const comparison: FolderComparison = {
    targetVersion: target.number,
    folder: folder ?? p.folderName ?? p.name,
    folderReturned: returned,
    reconnected: false,
    same: [],
    onlyShared: [],
    onlyHere: local
      .filter(([path]) => !target.files.has(path))
      .map(([path, file]) => ({ path, sizeBytes: file.size })),
    conflicts: [],
    downloadBytes: 0,
    inCommon: [...target.files].some(
      ([path, file]) => here.has(file.content) || (returned && existing.has(path)),
    ),
    profile: [...target.files.keys()].some((path) => path.endsWith(".als"))
      ? "ableton-live"
      : "generic",
    shown: JSON.stringify(local.map(([path, file]) => [path, file.content])),
  };
  return { comparison, target, here };
}

/** The folder `existing` read as the latest version plus the person's own changes; a folder
 * that came back is read against the version this computer had. */
function folderPlan(
  p: MockProject,
  existing: Files,
  choices: Record<string, ConflictChoice>,
  absent: AbsentFiles | null,
  folder: string | null,
  me: Member,
) {
  const { comparison, target, here } = startFolderComparison(p, existing, folder);
  const returned = comparison.folderReturned;
  const result: Files = new Map(existing);
  const written: FileChange[] = [];
  const backedUp: string[] = [];
  const taken = new Set([...existing.keys(), ...target.files.keys()].map((p) => p.toLowerCase()));
  for (const [path, theirs] of [...target.files].sort()) {
    const mine = existing.get(path);
    const file = { path, sizeBytes: theirs.size };
    if (same(mine, theirs)) {
      comparison.same.push(file);
      continue;
    }
    if (!mine) {
      comparison.onlyShared.push(file);
      if (returned && absent === "keep-removed") continue;
    } else {
      const { conflict, take, backup } = resolveConflict(
        path,
        daysAgo(4),
        target,
        me,
        taken,
        choices[path],
      );
      comparison.conflicts.push(conflict);
      if (conflict.copy) result.set(conflict.copy, mine);
      if (backup) backedUp.push(path);
      if (!take) continue;
    }
    result.set(path, theirs);
    written.push({ ...file, kind: mine ? "changed" : "added" });
    if (!here.has(theirs.content)) comparison.downloadBytes += theirs.size;
  }
  return { comparison, result, written, backedUp };
}

function applyRemote(
  path: string,
  local: FileState | undefined,
  remote: FileState | undefined,
  result: Files,
  preview: ChangePreview,
) {
  if (remote) {
    result.set(path, remote);
    preview.changes.push({ path, kind: local ? "changed" : "added", sizeBytes: remote.size });
    preview.downloadBytes += remote.size;
  } else if (local) {
    result.delete(path);
    preview.changes.push({ path, kind: "removed", sizeBytes: local.size });
  }
}

/** The next numbered `name (conflict, member, date[, n]).ext` no path in `taken` (lower case)
 * uses, as the engine picks it; the name is then taken too. */
function freeConflictName(path: string, member: string, taken: Set<string>) {
  const dot = path.lastIndexOf(".");
  const date = new Date().toISOString().slice(0, 10);
  for (let n = 1; ; n++) {
    const suffix = ` (conflict, ${member}, ${date}${n > 1 ? `, ${n}` : ""})`;
    const name =
      dot > path.lastIndexOf("/") + 1
        ? path.slice(0, dot) + suffix + path.slice(dot)
        : path + suffix;
    if (!taken.has(name.toLowerCase())) {
      taken.add(name.toLowerCase());
      return name;
    }
  }
}

function restorePreview(p: MockProject, number: number): ChangePreview {
  const local = p.local?.files ?? new Map<string, FileState>();
  const base = p.local ? versionFiles(p, p.local.base) : new Map<string, FileState>();
  const target = versionFiles(p, number);
  const changes = diff(local, target);
  const unshared = new Set(diff(base, local).map((c) => c.path));
  return {
    targetVersion: number,
    changes,
    backedUp: changes.filter((c) => c.kind !== "added" && unshared.has(c.path)).map((c) => c.path),
    keptLocal: [],
    conflicts: [],
    downloadBytes: sum(changes.filter((c) => c.kind !== "removed")),
    publishes: diff(latestVersion(p).files, target).length > 0 || latestVersion(p).deleted,
  };
}

const NOT_PORTABLE = /[<>:"\\|?*]|[. ]$/;

function problems(files: Files): FileProblem[] {
  const found: FileProblem[] = [];
  const byLowercase = new Map<string, string>();
  for (const [path, f] of [...files].sort(([a], [b]) => a.localeCompare(b))) {
    if (f.problem) found.push({ path, reason: f.problem, otherPath: null });
    if (path.split("/").some((part) => NOT_PORTABLE.test(part))) {
      found.push({ path, reason: "name-not-portable", otherPath: null });
    }
    const other = byLowercase.get(path.toLowerCase());
    if (other) found.push({ path, reason: "differs-only-by-case", otherPath: other });
    byLowercase.set(path.toLowerCase(), path);
  }
  return found;
}

function now() {
  return new Date().toISOString();
}

function minutesAgo(minutes: number) {
  return new Date(Date.now() - minutes * 60_000).toISOString();
}

function hoursAgo(hours: number) {
  return minutesAgo(hours * 60);
}

function daysAgo(days: number) {
  return hoursAgo(days * 24);
}

function file(size: number, content: string): FileState {
  return { size, content };
}

function version(
  number: number,
  author: Member,
  createdAt: string,
  message: string,
  files: Record<string, FileState> | Files,
  extra: Partial<VersionRecord> = {},
): VersionRecord {
  const map = files instanceof Map ? files : new Map(Object.entries(files));
  return { number, author, createdAt, message, deleted: false, files: map, ...extra };
}

let projectCounter = 0;

function project(
  name: string,
  versions: VersionRecord[],
  local: "latest" | "none" | { base: number; edit?: (files: Files) => void } = "latest",
  extra: Partial<MockProject> = {},
): MockProject {
  const p: MockProject = {
    id: `prj-${++projectCounter}`,
    name,
    versions,
    local: null,
    activity: [],
    ...extra,
  };
  if (local !== "none") {
    const base = local === "latest" ? latestVersion(p).number : local.base;
    const files = new Map(versionFiles(p, base));
    if (local !== "latest") local.edit?.(files);
    p.local = { base, files };
  }
  return p;
}

/** Builds each version from the previous one by applying `edits`. */
function history(
  steps: [Member, string, string, Record<string, FileState | null>, Partial<VersionRecord>?][],
): VersionRecord[] {
  const versions: VersionRecord[] = [];
  let files: Files = new Map();
  steps.forEach(([author, createdAt, message, edits, extra], index) => {
    files = new Map(files);
    for (const [path, f] of Object.entries(edits)) {
      if (f) files.set(path, f);
      else files.delete(path);
    }
    versions.push(version(index + 1, author, createdAt, message, files, extra));
  });
  return versions;
}

const ME: Member = { id: "mem-mia", name: "Mia" };
const ALEX: Member = { id: "mem-alex", name: "Alex" };
const SAM: Member = { id: "mem-sam", name: "Sam" };
const JO: Member = { id: "mem-jo", name: "Jo" };
const LENA: Member = { id: "mem-lena", name: "Lena" };

function demoRegisters(): MockRegister[] {
  projectCounter = 0;
  const midnight = history([
    [
      ME,
      daysAgo(21),
      "First sketch",
      {
        "Midnight Drive.als": file(2_100_000, "1"),
        "Samples/Imported/Kick 808.wav": file(1_200_000, "1"),
        "Samples/Imported/Rhodes loop.wav": file(14_600_000, "1"),
      },
    ],
    [
      ALEX,
      daysAgo(18),
      "Bass line and drums",
      {
        "Midnight Drive.als": file(2_400_000, "2"),
        "Samples/Recorded/Bass DI.wav": file(48_300_000, "2"),
      },
    ],
    [
      SAM,
      daysAgo(12),
      "Guide vocals",
      {
        "Midnight Drive.als": file(2_600_000, "3"),
        "Samples/Recorded/Vocals take 1.wav": file(52_000_000, "3"),
        "Samples/Recorded/Vocals take 2.wav": file(51_200_000, "3"),
      },
    ],
    [
      ME,
      daysAgo(9),
      "Arrangement for the second chorus",
      {
        "Midnight Drive.als": file(2_700_000, "4"),
      },
    ],
    [
      JO,
      daysAgo(6),
      "Synth pads, removed the old Rhodes loop",
      {
        "Midnight Drive.als": file(2_900_000, "5"),
        "Samples/Imported/Rhodes loop.wav": null,
        "Samples/Processed/Freeze/Pad freeze.wav": file(36_500_000, "5"),
      },
    ],
    [
      ME,
      daysAgo(2),
      "Tightened the drums",
      {
        "Midnight Drive.als": file(2_950_000, "6"),
      },
    ],
    [
      ALEX,
      hoursAgo(1.2),
      "Re-recorded the bridge vocals",
      {
        "Midnight Drive.als": file(3_100_000, "7"),
        "Samples/Recorded/Vocals bridge.wav": file(44_800_000, "7"),
        "Samples/Recorded/Vocals take 2.wav": null,
      },
    ],
  ]);

  const ferry = history([
    [
      SAM,
      daysAgo(30),
      "Assembly of the interviews",
      {
        "Ferry Documentary.prproj": file(18_000_000, "1"),
        "Footage/Interview Ruth.mov": file(1_400_000_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(14),
      "Trimmed the opening",
      {
        "Ferry Documentary.prproj": file(18_600_000, "2"),
      },
    ],
    [
      SAM,
      daysAgo(3),
      "Music and a new ending",
      {
        "Ferry Documentary.prproj": file(19_100_000, "3"),
        "Audio/Ending theme.wav": file(26_000_000, "3"),
      },
    ],
  ]);

  const glasshouse = history([
    [
      JO,
      daysAgo(40),
      "Logo sketches",
      {
        "Brand guide.indd": file(6_500_000, "1"),
        "Logo/Glasshouse logo.ai": file(3_200_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(33),
      "Colours and type",
      {
        "Brand guide.indd": file(7_900_000, "2"),
        "Swatches/Glasshouse.ase": file(12_000, "2"),
      },
    ],
    [
      ALEX,
      daysAgo(20),
      "Photos from the shop",
      {
        "Brand guide.indd": file(8_200_000, "3"),
        "Photos/Shop front.jpg": file(18_000_000, "3"),
        "Photos/Counter.jpg": file(18_200_000, "3"),
      },
    ],
    [
      JO,
      daysAgo(11),
      "Packaging mockups",
      {
        "Brand guide.indd": file(8_500_000, "4"),
        "Mockups/Paper bag.psd": file(61_000_000, "4"),
      },
    ],
    [
      JO,
      hoursAgo(4),
      "Print-ready guide with the new bag",
      {
        "Brand guide.indd": file(8_550_000, "5"),
        "Exports/Brand guide print.pdf": file(30_200_000, "5"),
      },
    ],
  ]);

  const northern = history([
    [ALEX, daysAgo(90), "First rough cut", { "Northern Lights.drp": file(900_000, "1") }],
    [
      ALEX,
      daysAgo(88),
      "Reordered the night scenes",
      { "Northern Lights.drp": file(1_100_000, "2") },
    ],
    [
      ME,
      daysAgo(80),
      "Voice-over draft",
      {
        "Northern Lights.drp": file(1_300_000, "3"),
        "Audio/Voice-over draft.wav": file(47_000_000, "3"),
      },
    ],
    [
      SAM,
      daysAgo(64),
      "Time-lapse from the ridge",
      {
        "Northern Lights.drp": file(1_700_000, "4"),
        "Footage/Ridge time-lapse.mov": file(410_000_000, "4"),
      },
    ],
    [JO, daysAgo(50), "Tried a faster pace", { "Northern Lights.drp": file(1_750_000, "5") }],
    [
      ME,
      daysAgo(49),
      "Back to version 4",
      { "Northern Lights.drp": file(1_700_000, "4") },
      {
        restoredFrom: 4,
      },
    ],
    [
      ALEX,
      daysAgo(30),
      "Final voice-over",
      {
        "Northern Lights.drp": file(1_900_000, "7"),
        "Audio/Voice-over final.wav": file(56_000_000, "7"),
        "Audio/Voice-over draft.wav": null,
      },
    ],
    [
      JO,
      daysAgo(8),
      "Colour grade for the festival",
      {
        "Northern Lights.drp": file(1_950_000, "8"),
        "Exports/Northern Lights festival.mov": file(88_000_000, "8"),
      },
    ],
  ]);

  const velvet = history([
    [
      ME,
      daysAgo(5),
      "Piano idea",
      {
        "Velvet Hour.als": file(800_000, "1"),
        "Samples/Recorded/Piano.wav": file(32_000_000, "1"),
      },
    ],
    [
      ALEX,
      daysAgo(4),
      "Brushes on the snare",
      {
        "Velvet Hour.als": file(950_000, "2"),
        "Samples/Recorded/Brushes.wav": file(29_000_000, "2"),
      },
    ],
  ]);

  const posters = history([
    [
      JO,
      daysAgo(60),
      "Print files for the festival posters",
      {
        "Poster series.indd": file(3_400_000, "1"),
        "Print/01 Harbour.tif": file(980_000_000, "1"),
        "Print/02 Lighthouse.tif": file(1_100_000_000, "1"),
        "Print/03 Ferris Wheel.tif": file(1_050_000_000, "1"),
        "Print/04 Last Ferry.tif": file(1_090_000_000, "1"),
      },
    ],
    [
      JO,
      daysAgo(45),
      "Brighter blues on the lighthouse",
      {
        "Print/02 Lighthouse.tif": file(1_100_000_000, "2"),
      },
    ],
  ]);

  const oldSite = history([
    [
      SAM,
      daysAgo(200),
      "Home page ideas",
      {
        "Website.sketch": file(1_200_000, "1"),
        "Images/Hero photo.jpg": file(65_000_000, "1"),
      },
    ],
    [JO, daysAgo(3), "Moved to the trash", {}, { deleted: true, files: new Map() }],
  ]);

  const studio: MockRegister = {
    info: {
      id: "reg-harbour-lane",
      name: "Harbour Lane Studio",
      folder: "/Users/mia/Projects/Harbour Lane Studio",
      me: ME,
      isOwner: true,
      storage: { provider: "google", name: "register-harbour-lane-k3x9", host: null },
    },
    unreadable: [
      {
        id: "prj-from-the-future",
        latest: 4,
        reason: "version 4 of the project was shared by a newer version of Register",
      },
    ],
    backups: [
      {
        id: "2026-11-28T18-04-11.512Z",
        createdAt: daysAgo(11),
        folder:
          "/Users/mia/Projects/Harbour Lane Studio/.register/backups/2026-11-28T18-04-11.512Z",
        files: ["Glasshouse Rebrand/Brand guide.indd", "Glasshouse Rebrand/Photos/Window.jpg"],
        sizeBytes: 14_200_000,
      },
    ],
    staged: [
      {
        project: "prj-6",
        sizeBytes: 640_000_000,
        folder: "/Users/mia/Projects/Harbour Lane Studio/.register/staging/prj-6",
      },
    ],
    projects: [
      project(
        "Midnight Drive",
        midnight,
        { base: 6 },
        {
          activity: [{ member: SAM, since: minutesAgo(48), elsewhere: false }],
        },
      ),
      project(
        "Ferry Documentary",
        ferry,
        {
          base: 3,
          edit: (files) => {
            files.set("Ferry Documentary.prproj", file(19_400_000, "mine"));
            files.set("Footage/Harbour at dawn.mov", file(227_000_000, "mine"));
          },
        },
        { loseNextShareTo: SAM },
      ),
      project("Glasshouse Rebrand", glasshouse, {
        base: 4,
        edit: (files) => {
          files.set("Brand guide.indd", file(8_600_000, "mine"));
          files.set("Photos/Window display.jpg", file(9_800_000, "mine"));
        },
      }),
      project(
        "Velvet Hour",
        velvet,
        {
          base: 2,
          edit: (files) => {
            files.set("Velvet Hour.als", file(1_000_000, "mine"));
            files.set("Samples/Recorded/Upright bass.wav", file(27_300_000, "mine"));
            files.delete("Samples/Recorded/Brushes.wav");
          },
        },
        {
          warnings: [
            {
              kind: "sample_outside_project",
              set: "Velvet Hour.als",
              sample: "/Users/mia/Music/Ableton/User Library/Samples/Vinyl crackle.wav",
              pack: null,
            },
            {
              kind: "sample_outside_project",
              set: "Velvet Hour.als",
              sample: "Drum Booth/Kits/Brush Kit.adg",
              pack: "Drum Booth",
            },
          ],
        },
      ),
      project("Northern Lights", northern, "latest", {
        activity: [{ member: ALEX, since: hoursAgo(2.5), elsewhere: false }],
        unreadable: [5],
      }),
      project("Festival Posters", posters, "none"),
      project("Old Website Mockups", oldSite, { base: 1 }),
    ],
    members: [ALEX, SAM, JO],
    trashDays: 30,
    adding: [
      {
        id: "prj-coastline",
        message: "First version",
        stored: 260_000_000,
        cancelled: false,
        folder: {
          name: "Coastline Sketches",
          fileCount: 64,
          sizeBytes: 610_000_000,
          files: sized("Coastline Sketches", 64, 610_000_000, "k"),
        },
      },
    ],
    newFolders: [
      {
        name: "Late Night Loops",
        fileCount: 142,
        sizeBytes: 901_000_000,
        files: sized("Late Night Loops", 142, 901_000_000, "l"),
      },
      {
        name: "Harbour Field Recordings",
        fileCount: 38,
        sizeBytes: 344_000_000,
        dropsConnection: true,
        files: sized("Harbour Field Recordings", 38, 344_000_000, "h"),
      },
      {
        name: "Choir Takes",
        fileCount: 21,
        sizeBytes: 158_000_000,
        files: sized("Choir Takes", 21, 158_000_000, "q"),
      },
      {
        name: "Untitled Idea 12",
        fileCount: 3,
        sizeBytes: 41_600_000,
        warnings: [
          {
            kind: "sample_missing",
            set: "Untitled Idea 12.als",
            sample: "Samples/Recorded/Hum 2.wav",
          },
        ],
        files: new Map([
          ["Untitled Idea 12.als", file(700_000, "n")],
          ["Samples/Recorded/Hum.wav", file(12_400_000, "n")],
          ["Samples/Recorded/Guitar idea.wav", file(28_500_000, "n")],
        ]),
      },
      {
        name: "Café Interview",
        fileCount: 3,
        sizeBytes: 1_312_000_000,
        files: new Map([
          ["Café Interview.prproj", file(12_000_000, "c")],
          ["Footage/Camera A.mov", file(820_000_000, "c")],
          ["Footage/Camera B.mov", file(480_000_000, "c")],
        ]),
      },
      {
        name: "Moodboard for May",
        fileCount: 6,
        sizeBytes: 98_300_000,
        files: new Map([
          ["Moodboard.psd", file(41_000_000, "s")],
          ["References", { size: 0, content: "s", problem: "link" }],
          ["Exports/Banner.psd", { size: 24_400_000, content: "s", problem: "still-being-saved" }],
          ["Photos/Beach.jpg", file(8_000_000, "s")],
          ["Photos/beach.jpg", file(8_000_000, "t")],
          ["Photos/Sunset: final?.jpg", file(16_900_000, "s")],
        ]),
      },
    ],
  };

  const film = history([
    [
      LENA,
      daysAgo(10),
      "Assembly cut",
      {
        "Reel 1.drp": file(2_200_000, "1"),
        "Footage/Reel 1 proxies.mov": file(740_000_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(7),
      "Titles and the opening shot",
      {
        "Reel 1.drp": file(2_500_000, "2"),
        "Graphics/Title card.png": file(6_400_000, "2"),
      },
    ],
  ]);

  const shortFilm: MockRegister = {
    info: {
      id: "reg-film",
      name: "Lena’s Short Film",
      folder: "/Users/mia/Projects/Lena Short Film",
      me: ME,
      isOwner: false,
      storage: { provider: "amazon", name: "lena-short-film", host: null },
    },
    unreadable: [],
    backups: [],
    staged: [],
    projects: [
      project("Reel 1", film),
      project(
        "Reel 2",
        film.slice(0, 1).map((v) => ({ ...v })),
      ),
    ],
    newFolders: [],
    adding: [],
    members: [],
    trashDays: 60,
  };

  return [studio, shortFilm];
}

const setupStorage: Record<"google" | "amazon", Storage> = {
  google: { provider: "google", name: "register-k3x9q2mz", host: null },
  amazon: { provider: "amazon", name: "register-k3x9q2mz7ab4", host: null },
};

const COMPUTER_NAME = "Mia’s MacBook Pro";

function setupSteps(
  provider: StorageProvider,
  options: string,
  computer: string | null,
): StorageSetup {
  const named =
    provider === "amazon" && computer
      ? `${options} --name ${btoa(String.fromCharCode(...new TextEncoder().encode(computer)))
          .replace(/\+/g, "-")
          .replace(/\//g, "_")
          .replace(/=+$/, "")}`
      : options;
  return {
    provider,
    url:
      provider === "amazon"
        ? "https://console.aws.amazon.com/cloudshell/home"
        : "https://shell.cloud.google.com/?show=terminal",
    command: `bash -c "$(echo IyEvYmluL2Jhc2gK… | base64 -d)" register-setup ${named}`.trimEnd(),
  };
}

function ownerAccessOption(provider: StorageProvider, mode: OwnerAccessMode): string {
  if (provider !== "amazon") return "--replace-owner-key";
  return mode === "add-one" ? "--add-device" : "--replace-owner-access";
}
