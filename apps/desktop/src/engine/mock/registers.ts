import { providerName } from "../../format";
import type {
  CreateRegisterInput,
  IdentityChoice,
  InviteDetails,
  OwnedDetails,
  OwnerAccessMode,
  OwnerAccessReplaced,
  RegisterEntry,
  RegisterInfo,
  SetupDetails,
  Storage,
  StorageProvider,
  StorageSetup,
  TrashRetention,
} from "../registerTypes";
import { EngineError } from "../types";
import { MockBase } from "./base";
import { type MockRegister, daysAgo, file, hoursAgo, version } from "./model";
import { ALEX, ME, history, project } from "./sampleData";

const INVITED_REGISTER = "Spring Catalogue";
const OWNED_REGISTER = "Riverside Sessions";

export class MockRegisters extends MockBase {
  private checkedInvite: { code: string } | null = null;
  private setup: SetupDetails | null = null;
  private ownerSetup: string | null = null;
  private ownerCheckId = 0;
  private pendingOwned: Storage | null = null;
  private checkedOwned: OwnedDetails | null = null;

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

  async checkSetupCode(setupCode: string, selected?: StorageProvider): Promise<SetupDetails> {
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
    if (selected && provider !== selected) {
      throw new EngineError(
        "setup-code-invalid",
        `Paste the setup code from ${providerName(selected)}.`,
      );
    }
    const details = { storage: setupStorage[provider] };
    if (selected) this.setup = details;
    await this.wait(300);
    return structuredClone(details);
  }

  forgetSetupCode(): Promise<void> {
    this.setup = null;
    this.ownerSetup = null;
    return this.settle(undefined);
  }

  openOwnedRegisterSetup(
    provider: StorageProvider,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup> {
    return this.settle(setupSteps(provider, ownerAccessOption(provider, mode), computer));
  }

  async beginOwnedCheck(setupCode: string): Promise<number> {
    const id = ++this.ownerCheckId;
    this.checkedOwned = null;
    this.pendingOwned = null;
    let storage: Storage = {
      provider: "amazon",
      name: "local-folder",
      host: "local-folder.invalid",
    };
    if (!this.trial) {
      storage = (await this.checkSetupCode(setupCode)).storage;
      this.setup = null;
    }
    if (this.ownerCheckId === id) this.pendingOwned = storage;
    return id;
  }

  forgetOwnedCheck(checkId: number): Promise<void> {
    if (checkId === this.ownerCheckId) {
      this.ownerCheckId++;
      this.pendingOwned = null;
      this.checkedOwned = null;
    }
    return this.settle(undefined);
  }

  async checkOwnedSetupCode(checkId: number): Promise<OwnedDetails> {
    await this.wait(600);
    const storage = this.pendingOwned;
    if (checkId !== this.ownerCheckId || !storage) {
      throw new EngineError(
        "setup-code-invalid",
        "Check the setup code again before opening the register.",
      );
    }
    this.pendingOwned = null;
    this.checkedOwned = {
      checkId,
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

  async openAsOwner(
    checkId: number,
    identity: IdentityChoice,
    folder: string,
  ): Promise<OwnerAccessReplaced> {
    await this.wait(600);
    const owned = this.checkedOwned;
    if (owned?.checkId !== checkId) {
      throw new EngineError(
        "setup-code-invalid",
        "Check the setup code again before opening the register.",
      );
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

const setupStorage: Record<"google" | "amazon", Storage> = {
  google: { provider: "google", name: "register-k3x9q2mz", host: null },
  amazon: { provider: "amazon", name: "register-k3x9q2mz7ab4", host: null },
};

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
