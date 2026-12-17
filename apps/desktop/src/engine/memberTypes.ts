export type MemberId = string;

export interface Member {
  id: MemberId;
  name: string;
}

/** An invite the owner just made. The code stays in the engine for `copyInvite` and
 * `saveInvite`. */
export interface InviteMade {
  member: string;
  /** Made up by the engine; shown once, to be sent separately from the code. */
  passphrase: string | null;
  codeLength: number;
}

export type InvitePart = "code" | "passphrase";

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
