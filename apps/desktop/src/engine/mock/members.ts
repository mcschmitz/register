import type { Ended, InviteMade, Member, OwnerDevices } from "../memberTypes";
import { EngineError } from "../types";
import { MockVersions } from "./versions";

export class MockMembers extends MockVersions {
  private created: InviteMade | null = null;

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
