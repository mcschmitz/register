import { CircleAlert, KeyRound } from "lucide-react";
import { useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import { useEngine } from "../engine/context";
import type { InviteDetails, RegisterInfo } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { Notice, errorMessage } from "../ui/ui";
import { InviteCodeForm, InviteDetailsCard, UseAnotherCode, useKeptInvite } from "./JoinRegister";

/** For a member's register whose saved access is gone or refused: a new invite code to the same
 * register gives this computer access again, in the same folder. */
export function JoinAgainScreen({ folder }: { folder: string }) {
  const engine = useEngine();
  const tasks = useTasks();
  const [details, setDetails] = useState<InviteDetails | null>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const joined = useKeptInvite();
  const name = folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder;

  const joinAgain = () => {
    setWorking(true);
    setError(null);
    engine.joinAgain(folder).then(
      (register) => {
        joined.current = true;
        tasks.notify(`You joined ${register.name} again.`);
        navigate({ screen: "register", registerId: register.id });
      },
      (caught: unknown) => {
        setError(caught);
        setWorking(false);
      },
    );
  };

  return (
    <>
      <TopBar back={{ href: href({ screen: "registers" }), label: "Back" }} />
      <main className="page narrow">
        <h1>Join again with a new invite code</h1>
        <p className="lead">
          Register can’t use this computer’s access to {name} anymore. Ask the owner for a new
          invite code to this register and paste it here. The files in this folder stay as they are.
        </p>
        {details === null ? (
          <InviteCodeForm onChecked={setDetails} />
        ) : (
          <form
            className="steps"
            onSubmit={(event) => {
              event.preventDefault();
              joinAgain();
            }}
          >
            <InviteDetailsCard details={details}>
              This code lets you join <strong>{details.registerName}</strong> again as{" "}
              <strong>{details.member.name}</strong>. What you share from now on shows this name.
            </InviteDetailsCard>
            {error !== null && (
              <Notice tone="problem" icon={CircleAlert}>
                {errorMessage(error)}
              </Notice>
            )}
            <div className="button-row">
              <UseAnotherCode
                disabled={working}
                onClick={() => {
                  setDetails(null);
                  setError(null);
                }}
              />
              <button type="submit" className="button button-primary" disabled={working}>
                {working ? "Joining…" : "Join again"}
              </button>
            </div>
          </form>
        )}
      </main>
    </>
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
