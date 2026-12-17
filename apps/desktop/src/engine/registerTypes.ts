import type { Member } from "./memberTypes";

export type RegisterId = string;

export type StorageProvider = "google" | "amazon" | "azure";

export const setupProviders = ["google", "amazon"] as const satisfies readonly StorageProvider[];
export type SetupProvider = (typeof setupProviders)[number];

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

export interface InviteDetails {
  register: RegisterId;
  registerName: string;
  /** Who the owner invited; joining makes this computer act as them. */
  member: Member;
  storage: Storage;
}

/** Where a checked setup code leads. The engine keeps the code for `createRegister`. */
export interface SetupDetails {
  attemptId: number;
  storage: Storage & { provider: SetupProvider };
}

/** How long projects stay in the trash before they are erased for good. */
export type TrashRetention = { days: number } | "never";

export interface StorageSetup {
  provider: SetupProvider;
  url: string;
  /** To run on the page at `url`. */
  command: string;
}

/** Someone who shared versions in a register, whom its owner can be on this computer. Names are
 * self-declared, as every author's is. */
interface KnownIdentity {
  /** With the name of their latest version. */
  member: Member;
  versions: number;
  lastShared: string;
}

/** Where a setup code for a register the owner has elsewhere leads. The engine keeps the code and
 * what it found for `openAsOwner`. */
export interface OwnedDetails {
  checkId: number;
  needsPendingFolder: boolean;
  registerName: string;
  storage: Storage;
  /** Most recently shared first. */
  identities: KnownIdentity[];
  /** Safety settings the online storage lacks, in plain words. */
  storageProblems: string[];
  /** False when the provider could not confirm that this access can add and remove people. */
  membersConfirmed: boolean;
}

/** Who the owner is on this computer: one of `OwnedDetails.identities`, or someone new. */

export type IdentityChoice = { kind: "known"; member: string } | { kind: "new"; name: string };

export interface OwnerAccessReplaced {
  register: RegisterInfo;
  /** Safety settings the online storage lacks, in plain words. */
  storageProblems: string[];
  /** False when the provider could not confirm that this access can add and remove people. */
  membersConfirmed: boolean;
}

export type FolderFor = { create: number } | { join: number } | { open: number } | "locate";

export interface CreateRegisterInput {
  attemptId: number;
  name: string;
  myName: string;
  folder: string;
  trashRetention: TrashRetention;
}
