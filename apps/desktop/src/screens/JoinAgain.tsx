import { KeyRound } from "lucide-react";
import { useState } from "react";
import { href, navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import { useEngine } from "../engine/context";
import type { InviteDetails, RegisterInfo } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { Notice } from "../ui/ui";
import { useSubmit } from "../ui/useSubmit";
import { JoinFrame, JoinStep, useKeptInvite } from "./JoinRegister";

/** For a member's register whose saved access is gone or refused: a new invite code to the same
 * register gives this computer access again, in the same folder. */
export function JoinAgainScreen({ folder }: { folder: string }) {
  const engine = useEngine();
  const tasks = useTasks();
  const [details, setDetails] = useState<InviteDetails | null>(null);
  const joining = useSubmit();
  const joined = useKeptInvite();
  const name = folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder;

  const joinAgain = () => {
    joining.submit(
      () => engine.joinAgain(folder),
      (register) => {
        joined.current = true;
        tasks.notify(`You joined ${register.name} again.`);
        navigate({ screen: "register", registerId: register.id });
      },
    );
  };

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
      onChecked={setDetails}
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
          onJoin={joinAgain}
          onAnotherCode={() => {
            setDetails(null);
          }}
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
