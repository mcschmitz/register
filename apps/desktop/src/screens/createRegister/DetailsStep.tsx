import { CircleAlert } from "lucide-react";
import { useId, useState } from "react";
import { useAppInfo, useEngine } from "../../engine/context";
import type { SetupDetails, TrashRetention } from "../../engine/registerTypes";
import { EngineError } from "../../engine/types";
import { Notice, errorMessage } from "../../ui/ui";
import { FolderPicker } from "../FolderPicker";
import { RetentionSelect, defaultRetention } from "../trashRetention";
import { Footer } from "./wizard";

export function DetailsStep({
  checked,
  onBack,
  onCreated,
  onSetupAgain,
  onCodeAgain,
}: {
  checked: SetupDetails | null;
  onBack?: () => void;
  onCreated: (registerId: string) => void;
  onSetupAgain: () => void;
  onCodeAgain: () => void;
}) {
  const engine = useEngine();
  const { trial } = useAppInfo();
  const [name, setName] = useState("");
  const [myName, setMyName] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const [retention, setRetention] = useState<TrashRetention>(defaultRetention);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { name: useId(), me: useId(), trash: useId(), trashHint: useId() };
  const complete = name.trim() && myName.trim() && folder && (trial || checked);
  const kind = error instanceof EngineError ? error.kind : null;

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!complete) return;
        setWorking(true);
        setError(null);
        engine
          .createRegister({
            name: name.trim(),
            myName: myName.trim(),
            folder,
            trashRetention: retention,
          })
          .then(
            (register) => {
              onCreated(register.id);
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
      <div className="field">
        <span className="field-label">Folder on this computer</span>
        <span className="muted small">
          Your projects will live in this folder. Choose an empty one or make a new one.
        </span>
        <FolderPicker folder={folder} onChange={setFolder} />
      </div>
      <div className="field">
        <label className="field-label" htmlFor={ids.trash}>
          Keep projects in the trash for
        </label>
        <RetentionSelect
          id={ids.trash}
          value={retention}
          onChange={setRetention}
          describedBy={ids.trashHint}
        />
        <span id={ids.trashHint} className="muted small">
          {retention === "never"
            ? "Projects stay in the trash until you erase them."
            : "After that they’re erased for good and their space is freed."}{" "}
          You can change this later in the register’s settings.
        </span>
      </div>
      {working && (
        <p className="muted" role="status">
          {trial
            ? "Creating the register…"
            : "Checking your online storage and creating the register. This can take a moment."}
        </p>
      )}
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          <p>{errorMessage(error)}</p>
          {(kind === "storage-not-ready" || kind === "storage-in-use") && (
            <button type="button" className="link-button" onClick={onSetupAgain}>
              Go back to the setup
            </button>
          )}
          {kind === "setup-code-invalid" && (
            <button type="button" className="link-button" onClick={onCodeAgain}>
              Paste the setup code again
            </button>
          )}
        </Notice>
      )}
      <Footer onBack={working ? undefined : onBack}>
        <button type="submit" className="button button-primary" disabled={!complete || working}>
          {working ? "Creating…" : "Create register"}
        </button>
      </Footer>
    </form>
  );
}
