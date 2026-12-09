import { CircleAlert } from "lucide-react";
import { useId, useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useEngine } from "../engine/context";
import { EngineError } from "../engine/types";
import { Notice, errorMessage } from "../ui/ui";
import { FolderPicker } from "./CreateRegister";

export function JoinRegister() {
  const engine = useEngine();
  const [inviteCode, setInviteCode] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [myName, setMyName] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { code: useId(), codeHint: useId(), pass: useId(), passHint: useId(), me: useId() };
  const complete = inviteCode.trim() && myName.trim() && folder;
  const needsPassphrase = error instanceof EngineError && error.kind === "passphrase-wrong";

  return (
    <>
      <TopBar back={{ href: href({ screen: "registers" }), label: "Back" }} />
      <main className="page narrow">
        <h1>Join with an invite code</h1>
        <p className="lead">
          The person who invited you sent you a code. It works only for you, so don’t pass it on.
        </p>
        <form
          className="steps"
          onSubmit={(event) => {
            event.preventDefault();
            if (!complete) return;
            setWorking(true);
            setError(null);
            engine
              .joinRegister({
                inviteCode,
                passphrase: passphrase || undefined,
                myName: myName.trim(),
                folder,
              })
              .then(
                (register) => {
                  navigate({ screen: "register", registerId: register.id });
                },
                (caught: unknown) => {
                  setError(caught);
                  setWorking(false);
                },
              );
          }}
        >
          <ol>
            <li className="step">
              <h2>Paste your invite code</h2>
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
                  aria-invalid={needsPassphrase || undefined}
                  onChange={(event) => {
                    setPassphrase(event.target.value);
                  }}
                />
              </div>
            </li>
            <li className="step">
              <h2>Tell the others who you are</h2>
              <div className="field">
                <label className="field-label" htmlFor={ids.me}>
                  Your name
                </label>
                <input
                  id={ids.me}
                  value={myName}
                  autoComplete="given-name"
                  onChange={(event) => {
                    setMyName(event.target.value);
                  }}
                />
              </div>
            </li>
            <li className="step">
              <h2>Choose a folder on this computer</h2>
              <p className="muted">Shared projects will be downloaded into this folder.</p>
              <FolderPicker folder={folder} onChange={setFolder} />
            </li>
          </ol>
          {error !== null && (
            <Notice tone="problem" icon={CircleAlert}>
              {errorMessage(error)}
            </Notice>
          )}
          <div className="button-row">
            <button type="submit" className="button button-primary" disabled={!complete || working}>
              {working ? "Joining…" : "Join"}
            </button>
          </div>
        </form>
      </main>
    </>
  );
}
