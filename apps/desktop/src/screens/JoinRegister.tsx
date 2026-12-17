import { CircleAlert, ShieldCheck } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useAppInfo, useEngine } from "../engine/context";
import type { InviteDetails } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { describeStorage } from "../format";
import { Notice, StorageText, errorMessage } from "../ui/ui";
import { FolderPicker } from "./FolderPicker";

export function JoinRegister() {
  const engine = useEngine();
  const [details, setDetails] = useState<InviteDetails | null>(null);
  const [folder, setFolder] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const joined = useKeptInvite();

  const join = () => {
    if (!folder) return;
    setWorking(true);
    setError(null);
    engine.joinRegister(folder).then(
      (register) => {
        joined.current = true;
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
        <h1>Join with an invite code</h1>
        <p className="lead">
          The person who invited you sent you a code. Keep it to yourself: anyone who has it, and
          the passphrase if there is one, can join as you and see everything in the register, until
          the owner removes your access.
        </p>
        {details === null ? (
          <InviteCodeForm onChecked={setDetails} />
        ) : (
          <form
            className="steps"
            onSubmit={(event) => {
              event.preventDefault();
              join();
            }}
          >
            <InviteDetailsCard details={details}>
              This code lets you join <strong>{details.registerName}</strong> as{" "}
              <strong>{details.member.name}</strong>.
            </InviteDetailsCard>
            <div className="step plain">
              <h2>Choose a folder on this computer</h2>
              <p className="muted">Shared projects will be downloaded into this folder.</p>
              <FolderPicker folder={folder} onChange={setFolder} />
            </div>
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
              <button type="submit" className="button button-primary" disabled={!folder || working}>
                {working ? "Joining…" : `Join ${details.registerName}`}
              </button>
            </div>
          </form>
        )}
      </main>
    </>
  );
}

/** The engine holds a checked code until it is used; leaving the screen lets go of it unless
 * the returned flag was set. */
export function useKeptInvite() {
  const engine = useEngine();
  const used = useRef(false);
  useEffect(
    () => () => {
      if (!used.current) void engine.forgetInvite();
    },
    [engine],
  );
  return used;
}

/** Asks for an invite code and its passphrase, and hands on where the code leads. */
export function InviteCodeForm({ onChecked }: { onChecked: (details: InviteDetails) => void }) {
  const engine = useEngine();
  const [inviteCode, setInviteCode] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { code: useId(), codeHint: useId(), pass: useId() };
  const passphraseAsked =
    error instanceof EngineError &&
    (error.kind === "passphrase-needed" || error.kind === "passphrase-wrong");

  const check = () => {
    setWorking(true);
    setError(null);
    engine.checkInvite(inviteCode, passphrase || null).then(
      (checked) => {
        setInviteCode("");
        setPassphrase("");
        setWorking(false);
        onChecked(checked);
      },
      (caught: unknown) => {
        setError(caught);
        setWorking(false);
      },
    );
  };

  return (
    <form
      className="steps"
      onSubmit={(event) => {
        event.preventDefault();
        if (inviteCode.trim()) check();
      }}
    >
      <div className="field">
        <label className="field-label" htmlFor={ids.code}>
          Invite code
        </label>
        <textarea
          id={ids.code}
          rows={3}
          value={inviteCode}
          spellCheck={false}
          autoComplete="off"
          aria-describedby={ids.codeHint}
          onChange={(event) => {
            setInviteCode(event.target.value);
          }}
        />
        <span id={ids.codeHint} className="muted small">
          It’s a long line of letters and numbers. Paste all of it.
        </span>
      </div>
      <div className="field">
        <label className="field-label" htmlFor={ids.pass}>
          Passphrase <span className="muted">(if you were given one)</span>
        </label>
        <input
          id={ids.pass}
          type="password"
          value={passphrase}
          autoComplete="off"
          aria-invalid={passphraseAsked || undefined}
          onChange={(event) => {
            setPassphrase(event.target.value);
          }}
        />
      </div>
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
      <div className="button-row">
        <button
          type="submit"
          className="button button-primary"
          disabled={!inviteCode.trim() || working}
        >
          {working ? "Checking…" : "Check the code"}
        </button>
      </div>
    </form>
  );
}

/** Where a checked invite code leads; `children` says what it grants. */
export function InviteDetailsCard({
  details,
  children,
}: {
  details: InviteDetails;
  children: ReactNode;
}) {
  const { trial } = useAppInfo();
  return (
    <section className="card invite-details" aria-label="Where this code leads">
      <ShieldCheck aria-hidden size={22} />
      <div>
        <p>{children}</p>
        <p className="muted">
          Its files are kept <StorageText words={describeStorage(details.storage, trial)} />.
        </p>
        <p className="muted small">
          Join only if you expected an invite to this register from someone you know.
        </p>
      </div>
    </section>
  );
}

export function UseAnotherCode({ disabled, onClick }: { disabled: boolean; onClick: () => void }) {
  const engine = useEngine();
  return (
    <button
      type="button"
      className="button"
      disabled={disabled}
      onClick={() => {
        void engine.forgetInvite();
        onClick();
      }}
    >
      Use another code
    </button>
  );
}
