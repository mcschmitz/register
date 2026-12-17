import { ExternalLink } from "lucide-react";
import { type ReactNode, useState } from "react";
import type { OwnerAccessMode, SetupProvider, StorageSetup } from "../engine/registerTypes";
import { ComputerNameField, fitsStorage, nameOrNull, useComputerName } from "./ComputerName";
import { SetupCommand } from "./SetupCommand";
import { setupWords } from "./setupProviders";

/** The steps at the provider that make the owner a setup code: open its page, run the command
 * there, and paste the code, which `children` asks for. */
export function OwnerAccessSteps({
  provider,
  madeWith,
  mode,
  open,
  onError,
  runs,
  children,
}: {
  provider: SetupProvider;
  /** Ends "sign in with the account", naming how the owner made the register. */
  madeWith: string;
  mode: OwnerAccessMode | null;
  open: (mode: OwnerAccessMode, computer: string | null) => Promise<StorageSetup>;
  onError: (error: unknown) => void;
  /** What the command does, after "paste it and press Enter". */
  runs: ReactNode;
  children: ReactNode;
}) {
  const [computer, setComputer] = useComputerName();
  const amazon = provider === "amazon";
  const named = amazon ? nameOrNull(computer) : null;
  const [opened, setSetup] = useState<StorageSetup | null>(null);
  const [openedFor, setOpenedFor] = useState({ mode, named });
  const setup =
    opened?.provider === provider && openedFor.mode === mode && openedFor.named === named
      ? opened
      : null;
  const words = setupWords[provider];

  return (
    <ol className="expect-list owner-access-steps">
      <li>
        <p>
          Open {words.name} and sign in with the {words.account} {madeWith}.
        </p>
        {amazon && <ComputerNameField value={computer} onChange={setComputer} />}
        <div className="button-row">
          <button
            type="button"
            className={setup ? "button" : "button button-primary"}
            disabled={mode === null || (amazon && !fitsStorage(computer))}
            onClick={() => {
              if (mode === null) return;
              onError(null);
              open(mode, named).then((result) => {
                setOpenedFor({ mode, named });
                setSetup(result);
              }, onError);
            }}
          >
            <ExternalLink aria-hidden size={18} />
            {setup ? "Open it again" : `Open ${words.name}`}
          </button>
        </div>
      </li>
      <li>
        <p>
          Copy this command, click into {words.panel}, paste it and press Enter. {runs}
        </p>
        {setup ? (
          <SetupCommand command={setup.command} />
        ) : (
          <p className="muted small">The command appears here once {words.name} is open.</p>
        )}
      </li>
      <li>{children}</li>
    </ol>
  );
}

/** In a trial, which needs no setup code, the one button that goes on. */
export function NoCodeInTrial({
  problem,
  working,
  label,
  workingLabel,
  onClick,
}: {
  problem: ReactNode;
  working: boolean;
  label: string;
  workingLabel: string;
  onClick: () => void;
}) {
  return (
    <>
      <p className="muted">In this trial no setup code is needed.</p>
      {problem}
      <div className="button-row">
        <button
          type="button"
          className="button button-primary"
          disabled={working}
          onClick={onClick}
        >
          {working ? workingLabel : label}
        </button>
      </div>
    </>
  );
}
