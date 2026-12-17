import { CircleAlert, ShieldCheck } from "lucide-react";
import { useId, useState } from "react";
import { useAppInfo, useEngine } from "../../engine/context";
import type { SetupDetails } from "../../engine/registerTypes";
import { describeStorage } from "../../format";
import { Notice, StorageText, errorMessage } from "../../ui/ui";
import { type SetupProvider, setupWords } from "../setupProviders";
import { Footer } from "./wizard";

export function CodeStep({
  provider,
  checked,
  onChecked,
  onBack,
  onNext,
}: {
  provider: SetupProvider;
  checked: SetupDetails | null;
  onChecked: (details: SetupDetails | null) => void;
  onBack: () => void;
  onNext: () => void;
}) {
  const engine = useEngine();
  const { trial } = useAppInfo();
  const [code, setCode] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { code: useId(), hint: useId() };

  if (checked) {
    return (
      <>
        <div className="card invite-details" role="status">
          <ShieldCheck aria-hidden size={22} />
          <div>
            <p>The setup code works.</p>
            <p className="muted">
              Your files will be kept{" "}
              <StorageText words={describeStorage(checked.storage, trial)} />.
            </p>
          </div>
        </div>
        <Footer onBack={onBack}>
          <button
            type="button"
            className="button"
            onClick={() => {
              void engine.forgetSetupCode();
              onChecked(null);
            }}
          >
            Use another code
          </button>
          <button type="button" className="button button-primary" onClick={onNext}>
            Next
          </button>
        </Footer>
      </>
    );
  }

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!code.trim()) return;
        setWorking(true);
        setError(null);
        engine.checkSetupCode(code).then(
          (details) => {
            setCode("");
            setWorking(false);
            onChecked(details);
          },
          (caught: unknown) => {
            setError(caught);
            setWorking(false);
          },
        );
      }}
    >
      <div className="field">
        <label className="field-label" htmlFor={ids.code}>
          Setup code
        </label>
        <textarea
          id={ids.code}
          rows={4}
          value={code}
          spellCheck={false}
          autoComplete="off"
          aria-describedby={ids.hint}
          onChange={(event) => {
            setCode(event.target.value);
          }}
        />
        <span id={ids.hint} className="muted small">
          It starts with “{setupWords[provider].codeStart}”. Paste all of it.
        </span>
      </div>
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
      <Footer onBack={onBack}>
        <button type="submit" className="button button-primary" disabled={!code.trim() || working}>
          {working ? "Checking…" : "Check the code"}
        </button>
      </Footer>
    </form>
  );
}
