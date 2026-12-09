import { CircleAlert, Copy, ExternalLink, Folder } from "lucide-react";
import { useId, useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useAppInfo, useEngine } from "../engine/context";
import type { StorageProvider, StorageSetup } from "../engine/types";
import { Notice, errorMessage } from "../ui/ui";

const providers: { id: StorageProvider; name: string }[] = [
  { id: "google", name: "Google Cloud" },
  { id: "amazon", name: "Amazon Web Services" },
  { id: "azure", name: "Microsoft Azure" },
];

export function CreateRegister() {
  const engine = useEngine();
  const { trial } = useAppInfo();
  const [name, setName] = useState("");
  const [myName, setMyName] = useState("");
  const [provider, setProvider] = useState<StorageProvider | null>(null);
  const [setup, setSetup] = useState<StorageSetup | null>(null);
  const [setupCode, setSetupCode] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { name: useId(), me: useId(), code: useId(), codeHint: useId() };
  const complete =
    name.trim() && myName.trim() && (trial || (provider && setupCode.trim())) && folder;

  return (
    <>
      <TopBar back={{ href: href({ screen: "registers" }), label: "Back" }} />
      <main className="page narrow">
        <h1>Create a register</h1>
        <p className="lead">
          A register is a set of projects you share with the same people.{" "}
          {trial
            ? "In this trial its files are kept in the trial folder on this computer."
            : "The files are kept in online storage that you own, so only you decide who gets in."}
        </p>
        <form
          className="steps"
          onSubmit={(event) => {
            event.preventDefault();
            if (!complete) return;
            setWorking(true);
            setError(null);
            engine
              .createRegister({
                name: name.trim(),
                myName: myName.trim(),
                setupCode: trial ? "" : setupCode,
                folder,
              })
              .then(
                (register) => {
                  setSetupCode("");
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
              <h2>Name it</h2>
              <div className="field">
                <label className="field-label" htmlFor={ids.name}>
                  Register name
                </label>
                <input
                  id={ids.name}
                  value={name}
                  placeholder="For example: Harbour Lane Studio"
                  onChange={(event) => {
                    setName(event.target.value);
                  }}
                />
              </div>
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
                <span className="muted small">Others see this next to your versions.</span>
              </div>
            </li>
            {!trial && (
              <li className="step">
                <h2>Choose where the files are kept</h2>
                <p className="muted">
                  Pick a company you have an account with, or make one. Each charges a small amount
                  for the space you use.
                </p>
                <fieldset className="choice-list">
                  <legend className="visually-hidden">Storage company</legend>
                  {providers.map((p) => (
                    <label key={p.id} className={provider === p.id ? "option selected" : "option"}>
                      <input
                        type="radio"
                        name="provider"
                        value={p.id}
                        checked={provider === p.id}
                        onChange={() => {
                          setProvider(p.id);
                          setSetup(null);
                        }}
                      />
                      <strong>{p.name}</strong>
                    </label>
                  ))}
                </fieldset>
                {provider && (
                  <div className="step-follow-up">
                    <p>
                      We’ll open a page that sets everything up for you. Sign in and follow it to
                      the end; it shows a setup code.
                    </p>
                    <button
                      type="button"
                      className="button"
                      onClick={() => {
                        setError(null);
                        engine.openStorageSetup(provider).then(setSetup, setError);
                      }}
                    >
                      <ExternalLink aria-hidden size={18} />
                      Open the setup page
                    </button>
                    {setup && (
                      <div className="setup-command">
                        <p className="muted small">
                          If the page asks for a command, copy this one and paste it there:
                        </p>
                        <code>{setup.command}</code>
                        <button
                          type="button"
                          className="button button-small"
                          onClick={() => {
                            void navigator.clipboard.writeText(setup.command);
                          }}
                        >
                          <Copy aria-hidden size={16} />
                          Copy
                        </button>
                      </div>
                    )}
                    <div className="field">
                      <label className="field-label" htmlFor={ids.code}>
                        Setup code
                      </label>
                      <textarea
                        id={ids.code}
                        rows={3}
                        value={setupCode}
                        aria-describedby={ids.codeHint}
                        spellCheck={false}
                        onChange={(event) => {
                          setSetupCode(event.target.value);
                        }}
                      />
                      <span id={ids.codeHint} className="muted small">
                        Paste the code the setup page shows at the end.
                      </span>
                    </div>
                  </div>
                )}
              </li>
            )}
            <li className="step">
              <h2>Choose a folder on this computer</h2>
              <p className="muted">Your projects will live in this folder.</p>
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
              {working ? "Creating…" : "Create register"}
            </button>
          </div>
        </form>
      </main>
    </>
  );
}

export function FolderPicker({
  folder,
  onChange,
}: {
  folder: string | null;
  onChange: (folder: string) => void;
}) {
  const engine = useEngine();
  return (
    <div className="folder-picker">
      {folder && (
        <span className="path folder-chosen">
          <Folder aria-hidden size={16} />
          {folder}
        </span>
      )}
      <button
        type="button"
        className="button"
        onClick={() => {
          void engine.chooseFolder().then((chosen) => {
            if (chosen) onChange(chosen);
          });
        }}
      >
        {folder ? "Choose another folder…" : "Choose folder…"}
      </button>
    </div>
  );
}
