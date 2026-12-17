import { KeyRound } from "lucide-react";
import { href } from "../app/route";
import type { RegisterInfo } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { Notice } from "../ui/ui";
import { JoinFrame, JoinStep, useInvite } from "./JoinRegister";

/** For a member's register whose saved access is gone or refused: a new invite code to the same
 * register gives this computer access again, in the same folder. */
export function JoinAgainScreen({ folder }: { folder: string }) {
  const { details, check, discard, joining, join } = useInvite(folder);
  const name = folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder;

  return (
    <JoinFrame
      title="Join again with a new invite code"
      lead={
        <>
          Register can’t use this computer’s access to {name} anymore. Ask the owner for a new
          invite code to this register and paste it here. The files in this folder stay as they are.
        </>
      }
      details={details}
      check={check}
    >
      {(checked) => (
        <JoinStep
          details={checked}
          grants={
            <>
              This code lets you join <strong>{checked.registerName}</strong> again as{" "}
              <strong>{checked.member.name}</strong>. What you share from now on shows this name.
            </>
          }
          joining={joining}
          ready
          joinLabel="Join again"
          onJoin={() => {
            join(folder);
          }}
          onAnotherCode={discard}
        />
      )}
    </JoinFrame>
  );
}

/** Shown instead of a failure when the storage refuses a member's access. */
export function MemberAccessRefused({ register }: { register: RegisterInfo }) {
  return (
    <Notice tone="problem" icon={KeyRound}>
      <p>
        The online storage refused your access. If the owner removed it, ask them for a new invite
        code and join again. Your files stay as they are.
      </p>
      <a className="link-button" href={href({ screen: "join-again", folder: register.folder })}>
        Join again with a new invite code…
      </a>
    </Notice>
  );
}

export function isMemberAccessRefused(register: RegisterInfo, error: unknown): boolean {
  return !register.isOwner && error instanceof EngineError && error.kind === "access-denied";
}
