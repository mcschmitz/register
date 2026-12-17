import { CircleAlert, ShieldCheck } from "lucide-react";
import { useRef, useState } from "react";
import { useAppInfo, useEngine } from "../../engine/context";
import type { SetupDetails } from "../../engine/registerTypes";
import { describeStorage } from "../../format";
import { Notice, StorageText, errorMessage } from "../../ui/ui";
import { useSubmit } from "../../ui/useSubmit";
import { SetupCodeField } from "../SetupCodeField";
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
  const { working, error, submit } = useSubmit();
  const cancelled = useRef(false);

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
        submit(
          () => engine.checkSetupCode(code, provider),
          (details) => {
            if (cancelled.current) return;
            setCode("");
            onChecked(details);
          },
          { idle: true },
        );
      }}
    >
      <SetupCodeField
        label="Setup code"
        value={code}
        onChange={setCode}
        codeStart={setupWords[provider].codeStart}
        advice="Paste all of it."
      />
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
      <Footer
        onBack={() => {
          cancelled.current = true;
          if (working) void engine.forgetSetupCode();
          onBack();
        }}
      >
        <button type="submit" className="button button-primary" disabled={!code.trim() || working}>
          {working ? "Checking…" : "Check the code"}
        </button>
      </Footer>
    </form>
  );
}
