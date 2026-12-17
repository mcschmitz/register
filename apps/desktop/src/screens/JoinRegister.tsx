import { CircleAlert, ShieldCheck } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useId, useRef, useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import { useAppInfo, useEngine } from "../engine/context";
import type { InviteDetails } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { describeStorage } from "../format";
import { Notice, StorageText, errorMessage } from "../ui/ui";
import { useSubmit } from "../ui/useSubmit";
import { FolderPicker } from "./FolderPicker";

type CheckedInvite = InviteDetails & { checkId: number };

export function JoinRegister() {
  const { details, check, discard, joining, join } = useInvite(null);
  const [folder, setFolder] = useState<string | null>(null);

  return (
    <JoinFrame
      title="Join with an invite code"
      lead={
        <>
          The person who invited you sent you a code. Keep it to yourself: anyone who has it, and
          the passphrase if there is one, can join as you and see everything in the register, until
          the owner removes your access.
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
              This code lets you join <strong>{checked.registerName}</strong> as{" "}
              <strong>{checked.member.name}</strong>.
            </>
          }
          joining={joining}
          ready={folder !== null}
          joinLabel={`Join ${checked.registerName}`}
          onJoin={() => {
            if (folder) join(folder);
          }}
          onAnotherCode={() => {
            discard();
            setFolder(null);
          }}
        >
          <div className="step plain">
            <h2>Choose a folder on this computer</h2>
            <p className="muted">Shared projects will be downloaded into this folder.</p>
            <FolderPicker
              target={{ join: checked.checkId }}
              folder={folder}
              onChange={setFolder}
              disabled={joining.working}
            />
          </div>
        </JoinStep>
      )}
    </JoinFrame>
  );
}

/** The page both ways of joining share: the invite code first, then `children` for where it
 * leads. */
export function JoinFrame({
  title,
  lead,
  details,
  check,
  children,
}: {
  title: string;
  lead: ReactNode;
  details: CheckedInvite | null;
  check: CheckInvite;
  children: (details: CheckedInvite) => ReactNode;
}) {
  return (
    <>
      <TopBar back={{ href: href({ screen: "registers" }), label: "Back" }} />
      <main className="page narrow">
        <h1>{title}</h1>
        <p className="lead">{lead}</p>
        {details === null ? <InviteCodeForm check={check} /> : children(details)}
      </main>
    </>
  );
}

/** Where a checked code leads and the button that joins with it; `grants` says what it gives and
 * `children` asks for anything else joining needs. */
export function JoinStep({
  details,
  grants,
  joining,
  ready,
  joinLabel,
  onJoin,
  onAnotherCode,
  children,
}: {
  details: InviteDetails;
  grants: ReactNode;
  joining: ReturnType<typeof useSubmit>;
  ready: boolean;
  joinLabel: string;
  onJoin: () => void;
  onAnotherCode: () => void;
  children?: ReactNode;
}) {
  const { working, error, setError } = joining;
  return (
    <form
      className="steps"
      onSubmit={(event) => {
        event.preventDefault();
        onJoin();
      }}
    >
      <InviteDetailsCard details={details}>{grants}</InviteDetailsCard>
      {children}
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
      <div className="button-row">
        <button
          type="button"
          className="button"
          disabled={working}
          onClick={() => {
            onAnotherCode();
            setError(null);
          }}
        >
          Use another code
        </button>
        <button type="submit" className="button button-primary" disabled={!ready || working}>
          {working ? "Joining…" : joinLabel}
        </button>
      </div>
    </form>
  );
}

type CheckInvite = (code: string, passphrase: string | null) => Promise<void>;

export function useInvite(rejoinFolder: string | null) {
  const engine = useEngine();
  const tasks = useTasks();
  const joining = useSubmit();
  const [details, setDetails] = useState<CheckedInvite | null>(null);
  const active = useRef<{ id?: number } | null>(null);

  const forget = useCallback(() => {
    const id = active.current?.id;
    active.current = null;
    if (id !== undefined) void engine.forgetInvite(id);
  }, [engine]);

  useEffect(() => forget, [forget]);

  const check: CheckInvite = async (code, passphrase) => {
    const attempt: { id?: number } = {};
    active.current = attempt;
    const id = await engine.beginInviteCheck(code, passphrase, rejoinFolder);
    if (active.current !== attempt) {
      void engine.forgetInvite(id);
      return;
    }
    attempt.id = id;
    const checked = await engine.checkInvite(id);
    if (active.current === attempt) setDetails({ ...checked, checkId: id });
  };

  const discard = () => {
    forget();
    setDetails(null);
  };

  const join = (folder: string) => {
    if (!details) return;
    const { checkId } = details;
    joining.submit(
      () =>
        rejoinFolder === null
          ? engine.joinRegister(checkId, folder)
          : engine.joinAgain(checkId, folder),
      (register) => {
        if (active.current?.id !== checkId) return;
        active.current = null;
        if (rejoinFolder !== null) tasks.notify(`You joined ${register.name} again.`);
        navigate({ screen: "register", registerId: register.id });
      },
    );
  };

  return { details, check, discard, joining, join };
}

function InviteCodeForm({ check }: { check: CheckInvite }) {
  const [inviteCode, setInviteCode] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const { working, error, submit } = useSubmit();
  const ids = { code: useId(), codeHint: useId(), pass: useId() };
  const passphraseAsked =
    error instanceof EngineError &&
    (error.kind === "passphrase-needed" || error.kind === "passphrase-wrong");

  const checkCode = () => {
    submit(
      () => check(inviteCode, passphrase || null),
      () => {
        setInviteCode("");
        setPassphrase("");
      },
      { idle: true },
    );
  };

  return (
    <form
      className="steps"
      onSubmit={(event) => {
        event.preventDefault();
        if (inviteCode.trim()) checkCode();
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
function InviteDetailsCard({ details, children }: { details: InviteDetails; children: ReactNode }) {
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
