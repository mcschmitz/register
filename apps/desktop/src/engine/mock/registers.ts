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
  SetupProvider,
  Storage,
  StorageSetup,
  TrashRetention,
} from "../registerTypes";
import { EngineError, requireSetupProvider } from "../types";
import { MockBase } from "./base";
import { type MockRegister, daysAgo, file, hoursAgo, version } from "./model";
import { ALEX, ME, history, project } from "./sampleData";

const INVITED_REGISTER = "Spring Catalogue";
const OWNED_REGISTER = "Riverside Sessions";

export class MockRegisters extends MockBase {
  private inviteCheckId = 0;
  private inviteCheck: {
    incomplete: boolean;
    needsPassphrase: boolean;
    rejoinFolder: string | null;
    checked: boolean;
  } | null = null;
  private nextAttempt = 0;
  private setup: SetupDetails | null = null;
  private ownerSetup: { attemptId: number; folder: string } | null = null;
  private ownerCheckId = 0;
  private pendingOwned: Storage | null = null;
  private checkedOwned: OwnedDetails | null = null;

  listRegisters(): Promise<RegisterEntry[]> {
    return this.settle([
      ...this.registers.map((r): RegisterEntry => ({ state: "open", register: r.info })),
      ...this.unavailable,
    ]);
  }

  async openStorageSetup(provider: SetupProvider, computer: string | null): Promise<StorageSetup> {
    return this.settle(setupSteps(requireSetupProvider(provider), "", computer));
  }

  chooseFolder(): Promise<string | null> {
    return this.settle("/Users/mia/Projects/Register");
  }

  private storageForCode(setupCode: string): SetupDetails["storage"] {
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
    return setupStorage[provider];
  }

  async checkSetupCode(setupCode: string, selected: SetupProvider | null): Promise<SetupDetails> {
    this.setup = null;
    const storage =
      this.trial && !setupCode
        ? { provider: "amazon" as const, name: "local-folder", host: "local-folder.invalid" }
        : this.storageForCode(setupCode);
    if (!this.trial && storage.provider !== selected) {
      throw new EngineError(
        "setup-code-invalid",
        `Paste the setup code from ${providerName(selected ?? storage.provider)}.`,
      );
    }
    const details = { attemptId: ++this.nextAttempt, storage };
    this.setup = details;
    await this.wait(300);
    return structuredClone(details);
  }

  forgetSetupCode(attemptId: number): Promise<void> {
    if (this.setup?.attemptId === attemptId) this.setup = null;
    if (this.ownerSetup?.attemptId === attemptId) this.ownerSetup = null;
    return this.settle(undefined);
  }

  async openOwnedRegisterSetup(
    provider: SetupProvider,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup> {
    const supported = requireSetupProvider(provider);
    return this.settle(setupSteps(supported, ownerAccessOption(supported, mode), computer));
  }

  async beginOwnedCheck(setupCode: string): Promise<number> {
    const id = ++this.ownerCheckId;
    this.checkedOwned = null;
    this.pendingOwned = null;
    this.pendingOwned = this.trial
      ? { provider: "amazon", name: "local-folder", host: "local-folder.invalid" }
      : this.storageForCode(setupCode);
    return this.settle(id);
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
      needsPendingFolder: false,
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

  async openOwnerAccessSetup(
    folder: string,
    mode: OwnerAccessMode,
    computer: string | null,
  ): Promise<StorageSetup> {
    const storage =
      this.registers.find((r) => r.info.folder === folder)?.info.storage ?? setupStorage.google;
    const provider = requireSetupProvider(storage.provider);
    const option = ownerAccessOption(provider, mode);
    return this.settle(setupSteps(provider, `${option} ${storage.name}`, computer));
  }

  async checkOwnerSetupCode(folder: string, setupCode: string): Promise<number> {
    this.ownerSetup = null;
    if (!this.trial || setupCode) this.storageForCode(setupCode);
    const attemptId = ++this.nextAttempt;
    this.ownerSetup = { attemptId, folder };
    return this.settle(attemptId);
  }

  async replaceOwnerAccess(attemptId: number, folder: string): Promise<OwnerAccessReplaced> {
    if (this.ownerSetup?.attemptId !== attemptId || this.ownerSetup.folder !== folder) {
      throw new EngineError("setup-code-invalid", "Paste the new setup code again.");
    }
    const replacing = this.ownerSetup;
    await this.wait(600);
    if (this.ownerSetup === replacing) this.ownerSetup = null;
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
    const setup = this.setup;
    if (!setup || setup.attemptId !== input.attemptId) {
      throw new EngineError("setup-code-invalid", "Paste the setup code again, then check it.");
    }
    await this.wait(900);
    const register = emptyRegister({
      id: this.id("reg"),
      name: input.name,
      folder: input.folder,
      me: { id: this.id("mem"), name: input.myName },
      isOwner: true,
      storage: setup.storage,
    });
    register.trashDays = input.trashRetention === "never" ? null : input.trashRetention.days;
    if (this.setup === setup) this.setup = null;
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return register.info;
  }

  beginInviteCheck(inviteCode: string, passphrase: string | null, rejoinFolder: string | null) {
    const code = inviteCode.trim();
    this.inviteCheck = {
      incomplete: code.length < 20,
      needsPassphrase: code.startsWith("P") && !passphrase,
      rejoinFolder,
      checked: false,
    };
    return this.settle(++this.inviteCheckId);
  }

  private requireInvite(checkId: number) {
    if (!this.inviteCheck || checkId !== this.inviteCheckId) throw checkInviteAgain();
    return this.inviteCheck;
  }

  async checkInvite(checkId: number): Promise<InviteDetails> {
    await this.wait(300);
    const invite = this.requireInvite(checkId);
    if (invite.incomplete) {
      throw new EngineError(
        "invite-code-invalid",
        "The invite code is incomplete or was changed. Copy the whole code again.",
      );
    }
    if (invite.needsPassphrase) {
      throw new EngineError(
        "passphrase-needed",
        "This invite code is protected by a passphrase. Enter the passphrase you were given.",
      );
    }
    invite.checked = true;
    return {
      register: "reg-tour",
      registerName: INVITED_REGISTER,
      member: { id: "mem-mia-tour", name: "Mia" },
      storage: { provider: "google", name: "register-alex-q2v8", host: null },
    };
  }

  forgetInvite(checkId: number): Promise<void> {
    if (checkId === this.inviteCheckId) this.inviteCheck = null;
    return this.settle(undefined);
  }

  private useInvite(checkId: number, rejoinFolder: string | null) {
    const invite = this.requireInvite(checkId);
    if (!invite.checked || invite.rejoinFolder !== rejoinFolder) throw checkInviteAgain();
    this.inviteCheck = null;
  }

  async joinRegister(checkId: number, folder: string): Promise<RegisterInfo> {
    await this.wait(600);
    this.useInvite(checkId, null);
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

  async joinAgain(checkId: number, folder: string): Promise<RegisterInfo> {
    await this.wait(600);
    this.useInvite(checkId, folder);
    this.unavailable = this.unavailable.filter((entry) => entry.folder !== folder);
    this.registers = this.registers.filter((r) => r.info.folder !== folder);
    const register = emptyRegister({
      id: "reg-tour",
      name: INVITED_REGISTER,
      folder,
      me: { id: "mem-mia-tour", name: "Mia" },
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

const setupStorage: Record<SetupProvider, SetupDetails["storage"]> = {
  google: { provider: "google", name: "register-k3x9q2mz", host: null },
  amazon: { provider: "amazon", name: "register-k3x9q2mz7ab4", host: null },
};

const setupUrls: Record<SetupProvider, string> = {
  google: "https://shell.cloud.google.com/?show=terminal",
  amazon: "https://console.aws.amazon.com/cloudshell/home",
};

function setupSteps(
  provider: SetupProvider,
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
    url: setupUrls[provider],
    command: `bash -c "$(echo IyEvYmluL2Jhc2gK… | base64 -d)" register-setup ${named}`.trimEnd(),
  };
}

const ownerAccessOptions: Record<SetupProvider, Record<OwnerAccessMode, string | null>> = {
  google: { "replace-all": "--replace-owner-key", "add-one": null },
  amazon: { "replace-all": "--replace-owner-access", "add-one": "--add-device" },
};

function ownerAccessOption(provider: SetupProvider, mode: OwnerAccessMode): string {
  const option = ownerAccessOptions[provider][mode];
  if (!option) {
    throw new EngineError(
      "unsupported",
      "This isn’t possible with this kind of online storage yet.",
    );
  }
  return option;
}

function checkInviteAgain() {
  return new EngineError(
    "invite-code-invalid",
    "Choose “Use another code” and check the invite code again before joining.",
  );
}
