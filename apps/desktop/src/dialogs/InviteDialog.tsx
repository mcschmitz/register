import { Check, CircleAlert, Copy, FileDown, KeyRound, UserPlus } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { useAppInfo, useEngine } from "../engine/context";
import type { InviteMade, InvitePart } from "../engine/memberTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { splitPath } from "../format";
import { Modal, Notice, errorMessage } from "../ui/ui";

export function InviteDialog({
  register,
  onClose,
  onInvited,
}: {
  register: RegisterInfo;
  onClose: () => void;
  onInvited: () => void;
}) {
  const engine = useEngine();
  const [name, setName] = useState("");
  const [withPassphrase, setWithPassphrase] = useState(true);
  const [made, setMade] = useState<InviteMade | null>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { name: useId(), nameHint: useId(), pass: useId(), passHint: useId() };

  // The engine keeps the code until the dialog closes.
  useEffect(
    () => () => {
      void engine.forgetCreatedInvite();
    },
    [engine],
  );

  if (made) {
    return (
      <Modal
        title={`Invite for ${made.member}`}
        onClose={onClose}
        footer={
          <button type="button" className="button button-primary" onClick={onClose}>
            Done
          </button>
        }
      >
        <InviteReady register={register} made={made} />
      </Modal>
    );
  }

  return (
    <Modal
      title="Invite someone"
      onClose={onClose}
      busy={working}
      footer={
        <>
          <button type="button" className="button" onClick={onClose} disabled={working}>
            Cancel
          </button>
          <button
            type="submit"
            form="invite-form"
            className="button button-primary"
            disabled={!name.trim() || working}
          >
            <UserPlus aria-hidden size={18} />
            {working ? "Making the invite…" : "Make invite"}
          </button>
        </>
      }
    >
      <form
        id="invite-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (!name.trim()) return;
          setWorking(true);
          setError(null);
          engine.invite(register.id, name.trim(), withPassphrase).then(
            (invite) => {
              setMade(invite);
              setWorking(false);
              onInvited();
            },
            (caught: unknown) => {
              setError(caught);
              setWorking(false);
            },
          );
        }}
      >
        <div className="field">
          <label className="field-label" htmlFor={ids.name}>
            Their name
          </label>
          <input
            id={ids.name}
            value={name}
            disabled={working}
            aria-describedby={ids.nameHint}
            onChange={(event) => {
              setName(event.target.value);
            }}
          />
          <span id={ids.nameHint} className="muted small">
            Others in {register.name} see this name next to what they share.
          </span>
        </div>
        <label className="check-option" htmlFor={ids.pass}>
          <input
            id={ids.pass}
            type="checkbox"
            checked={withPassphrase}
            disabled={working}
            aria-describedby={ids.passHint}
            onChange={(event) => {
              setWithPassphrase(event.target.checked);
            }}
          />
          <span>
            <strong>Protect it with a passphrase</strong>
            <span id={ids.passHint} className="muted small">
              Register makes one up. Send it a different way than the code, a phone call for
              example, so the code alone isn’t enough to get in.
            </span>
          </span>
        </label>
        {!withPassphrase && (
          <Notice tone="warn" icon={CircleAlert}>
            Without a passphrase, anyone who gets the code can join {register.name} as{" "}
            {name.trim() || "this person"} and see everything in it, until you remove their access.
          </Notice>
        )}
        {error !== null && (
          <Notice tone="problem" icon={CircleAlert}>
            {errorMessage(error)}
          </Notice>
        )}
      </form>
    </Modal>
  );
}

function InviteReady({ register, made }: { register: RegisterInfo; made: InviteMade }) {
  const engine = useEngine();
  const { trial, savesPrivateFiles } = useAppInfo();
  const [done, setDone] = useState<Partial<Record<InvitePart | "saved", string>>>({});
  const [error, setError] = useState<unknown>(null);

  const copy = (part: InvitePart) => {
    setError(null);
    engine.copyInvite(part).then(() => {
      setDone({ [part]: "Copied" });
    }, setError);
  };

  return (
    <>
      <p>
        Send {made.member} this invite code. It’s {made.codeLength.toLocaleString()} characters
        long, so copy it into a message or save it as a file and send that.
      </p>
      <div className="button-row">
        <button
          type="button"
          className="button button-primary"
          onClick={() => {
            copy("code");
          }}
        >
          {done.code ? <Check aria-hidden size={18} /> : <Copy aria-hidden size={18} />}
          {done.code ? "Copied" : "Copy invite code"}
        </button>
        <button
          type="button"
          className="button"
          onClick={() => {
            setError(null);
            engine.saveInvite().then((file) => {
              if (file) setDone({ saved: splitPath(file.replaceAll("\\", "/"))[0] });
            }, setError);
          }}
        >
          <FileDown aria-hidden size={18} />
          Save as file…
        </button>
      </div>
      {!savesPrivateFiles && (
        <p className="muted small">
          Choose a folder only you can read. If you replace an existing file, anyone who could read
          it before can read the invite.
        </p>
      )}
      {done.saved && (
        <p className="muted small" role="status">
          Saved as “{done.saved}”.
        </p>
      )}
      {made.passphrase && (
        <section className="passphrase" aria-label="Passphrase">
          <h3>
            <KeyRound aria-hidden size={18} /> Passphrase
          </h3>
          <p className="passphrase-text">{made.passphrase}</p>
          <button
            type="button"
            className="button button-small"
            onClick={() => {
              copy("passphrase");
            }}
          >
            {done.passphrase ? <Check aria-hidden size={16} /> : <Copy aria-hidden size={16} />}
            {done.passphrase ? "Copied" : "Copy passphrase"}
          </button>
          <p className="muted small">
            Shown only now. Send it a different way than the code: read it out on the phone, for
            example, or send it in another app.
          </p>
        </section>
      )}
      <p className="muted small">
        {made.passphrase
          ? `Whoever has this code and the passphrase can join ${register.name} as ${made.member} and see everything in it, until you remove their access.`
          : `Whoever gets this code can join ${register.name} as ${made.member} and see everything in it, until you remove their access.`}
        {trial && " In this trial it works only in another trial window on this computer."}
      </p>
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
    </>
  );
}
