import { CircleAlert } from "lucide-react";
import { useId, useState } from "react";
import { useAppInfo, useEngine } from "../../engine/context";
import type { TrashRetention } from "../../engine/registerTypes";
import { EngineError } from "../../engine/types";
import { NameField } from "../../ui/NameField";
import { Notice, errorMessage } from "../../ui/ui";
import { useSubmit } from "../../ui/useSubmit";
import { FolderPicker } from "../FolderPicker";
import { RetentionSelect, defaultRetention } from "../trashRetention";
import { Footer } from "./wizard";

export function DetailsStep({
  attemptId,
  onBack,
  onCreated,
  onSetupAgain,
  onCodeAgain,
}: {
  attemptId: number;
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
  const { working, error, submit } = useSubmit();
  const complete = name.trim() && myName.trim() && folder;

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!complete) return;
        submit(
          () =>
            engine.createRegister({
              attemptId,
              name: name.trim(),
              myName: myName.trim(),
              folder,
              trashRetention: retention,
            }),
          (register) => {
            onCreated(register.id);
          },
        );
      }}
    >
      <NameField
        label="Register name"
        value={name}
        placeholder="For example: Harbour Lane Studio"
        onChange={setName}
      />
      <NameField
        label="Your name"
        value={myName}
        autoComplete="given-name"
        onChange={setMyName}
        hint="Others see this next to your versions."
      />
      <FolderField attemptId={attemptId} disabled={working} folder={folder} onChange={setFolder} />
      <TrashField retention={retention} onChange={setRetention} />
      {working && <Creating trial={trial} />}
      {error !== null && (
        <CreateProblem error={error} onSetupAgain={onSetupAgain} onCodeAgain={onCodeAgain} />
      )}
      <Footer onBack={working ? undefined : onBack}>
        <button type="submit" className="button button-primary" disabled={!complete || working}>
          {working ? "Creating…" : "Create register"}
        </button>
      </Footer>
    </form>
  );
}

function FolderField({
  attemptId,
  disabled,
  folder,
  onChange,
}: {
  attemptId: number;
  disabled: boolean;
  folder: string | null;
  onChange: (folder: string) => void;
}) {
  return (
    <div className="field">
      <span className="field-label">Folder on this computer</span>
      <span className="muted small">
        Your projects will live in this folder. Choose an empty one or make a new one.
      </span>
      <FolderPicker
        target={{ create: attemptId }}
        disabled={disabled}
        folder={folder}
        onChange={onChange}
      />
    </div>
  );
}

function Creating({ trial }: { trial: boolean }) {
  return (
    <p className="muted" role="status">
      {trial
        ? "Creating the register…"
        : "Checking your online storage and creating the register. This can take a moment."}
    </p>
  );
}

function TrashField({
  retention,
  onChange,
}: {
  retention: TrashRetention;
  onChange: (retention: TrashRetention) => void;
}) {
  const ids = { trash: useId(), trashHint: useId() };
  return (
    <div className="field">
      <label className="field-label" htmlFor={ids.trash}>
        Keep projects in the trash for
      </label>
      <RetentionSelect
        id={ids.trash}
        value={retention}
        onChange={onChange}
        describedBy={ids.trashHint}
      />
      <span id={ids.trashHint} className="muted small">
        {retention === "never"
          ? "Projects stay in the trash until you erase them."
          : "After that they’re erased for good and their space is freed."}{" "}
        You can change this later in the register’s settings.
      </span>
    </div>
  );
}

function CreateProblem({
  error,
  onSetupAgain,
  onCodeAgain,
}: {
  error: unknown;
  onSetupAgain: () => void;
  onCodeAgain: () => void;
}) {
  const kind = error instanceof EngineError ? error.kind : null;
  return (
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
  );
}
