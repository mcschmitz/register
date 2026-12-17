import { CircleAlert, ExternalLink, KeyRound, ShieldCheck } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useEngine } from "../../engine/context";
import type { StorageSetup } from "../../engine/registerTypes";
import { Notice, errorMessage } from "../../ui/ui";
import { ComputerNameField, fitsStorage, nameOrNull, useComputerName } from "../ComputerName";
import { type SetupProvider, setupWords } from "../setupProviders";
import { Fact, Footer } from "./wizard";

export function OpenStep({
  provider,
  setup,
  onOpened,
  onBack,
  onNext,
}: {
  provider: SetupProvider;
  setup: StorageSetup | null;
  onOpened: (setup: StorageSetup | null) => void;
  onBack: () => void;
  onNext: () => void;
}) {
  const engine = useEngine();
  const [error, setError] = useState<unknown>(null);
  const request = useRef(0);
  const [computer, setComputer] = useComputerName();
  const { name } = setupWords[provider];
  useEffect(
    () => () => {
      request.current++;
    },
    [],
  );

  function open() {
    setError(null);
    const named = provider === "amazon" ? nameOrNull(computer) : null;
    const current = ++request.current;
    engine.openStorageSetup(provider, named).then(
      (opened) => {
        if (request.current === current) onOpened(opened);
      },
      (error: unknown) => {
        if (request.current === current) setError(error);
      },
    );
  }

  return (
    <>
      {provider === "google" ? (
        <>
          <p>
            Register opens Google Cloud in your browser, on a page called Cloud Shell. Sign in with
            your Google account if it asks.
          </p>
          <ul className="fact-list">
            <Fact icon={ShieldCheck}>
              If you’ve never used Google Cloud, Google first asks you to accept its terms.
            </Fact>
            <Fact icon={KeyRound}>
              A dark panel opens at the bottom of the page. The setup command goes there in the next
              step.
            </Fact>
          </ul>
        </>
      ) : (
        <>
          <p>
            Register opens Amazon Web Services in your browser, on a page called CloudShell. Sign in
            to your Amazon account if it asks.
          </p>
          <ul className="fact-list">
            <Fact icon={ShieldCheck}>
              Sign in with the email address and password of the account, or as someone allowed to
              manage it.
            </Fact>
            <Fact icon={KeyRound}>
              A dark window opens on the page. If Amazon shows a welcome message first, close it.
              The setup command goes into the dark window in the next step.
            </Fact>
          </ul>
        </>
      )}
      {provider === "amazon" && (
        <ComputerNameField
          value={computer}
          onChange={(changed) => {
            request.current++;
            setComputer(changed);
            onOpened(null);
          }}
        />
      )}
      <div className="button-row">
        <button
          type="button"
          className={setup ? "button" : "button button-primary"}
          disabled={provider === "amazon" && !fitsStorage(computer)}
          onClick={open}
        >
          <ExternalLink aria-hidden size={18} />
          {setup ? "Open it again" : `Open ${name}`}
        </button>
      </div>
      {setup && (
        <p className="muted small">
          Didn’t open? Go to <span className="path">{new URL(setup.url).host}</span> in your
          browser.
        </p>
      )}
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
      <Footer onBack={onBack}>
        <button type="button" className="button button-primary" disabled={!setup} onClick={onNext}>
          Next
        </button>
      </Footer>
    </>
  );
}
