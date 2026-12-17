import { CircleAlert, CircleCheck, KeyRound, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import { useAppInfo, useEngine } from "../engine/context";
import type {
  OwnerAccessMode,
  OwnerAccessReplaced,
  RegisterInfo,
  StorageSetup,
} from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { providerName } from "../format";
import { Notice, errorMessage } from "../ui/ui";
import { Choices } from "./Choices";
import { NoCodeInTrial, OwnerAccessSteps } from "./OwnerAccessSteps";
import { SetupCodeField } from "./SetupCodeField";
import { setupWords } from "./setupProviders";
import { useSetupAttempt } from "./useSetupAttempt";

export function WhenToReplace() {
  return (
    <p>
      If you lost a computer or a setup code may have leaked, replace owner access on all your
      computers. Google Cloud always does this. Amazon Web Services also lets you add this computer
      while keeping the others’ access. Only paste a setup code you made yourself in your own
      account. Your projects and members stay as they are.
    </p>
  );
}

/** Failures after which the new code, kept by the engine, is worth trying again. */
const tryAgain = new Set(["setup-code-refused", "offline", "storage-failed"]);

/** The steps that give this computer new owner access to the register in `folder`. */
export function ReplaceOwnerAccess({
  folder,
  onReplaced,
}: {
  folder: string;
  onReplaced?: (replaced: OwnerAccessReplaced) => void;
}) {
  const engine = useEngine();
  const { trial } = useAppInfo();
  const [steps, setSteps] = useState<StorageSetup | null>(null);
  const [chosen, setChosen] = useState<OwnerAccessMode | null>(null);
  const replacing = useReplace(folder, onReplaced);
  const { setError } = replacing;
  const amazon = steps?.provider === "amazon";
  const mode = amazon ? chosen : "replace-all";

  useEffect(() => {
    if (!trial) engine.ownerAccessSteps(folder).then(setSteps, setError);
  }, [engine, folder, trial, setError]);

  if (replacing.done) return <Replaced done={replacing.done} />;

  const problem = replacing.error !== null && (
    <Notice tone="problem" icon={CircleAlert}>
      {errorMessage(replacing.error)}
    </Notice>
  );

  if (trial) {
    return (
      <NoCodeInTrial
        problem={problem}
        working={replacing.working}
        label="Replace owner access"
        workingLabel="Replacing…"
        onClick={() => void replacing.replace()}
      />
    );
  }

  if (!steps) return problem || null;

  return (
    <>
      {amazon && <OtherComputers chosen={chosen} onChange={setChosen} />}
      <OwnerAccessSteps
        provider={steps.provider}
        madeWith="you created this register with"
        mode={mode}
        open={(opening, computer) => engine.openOwnerAccessSetup(folder, opening, computer)}
        onError={setError}
        runs={whatTheCommandDoes(amazon, mode)}
      >
        <NewCodeForm
          replacing={replacing}
          codeStart={setupWords[steps.provider].codeStart}
          mode={mode}
          problem={problem}
        />
      </OwnerAccessSteps>
    </>
  );
}

function useReplace(
  folder: string,
  onReplaced: ((replaced: OwnerAccessReplaced) => void) | undefined,
) {
  const engine = useEngine();
  const [code, setCode] = useState("");
  const { check, checked, discard, finish } = useSetupAttempt<{ attemptId: number }>();
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [done, setDone] = useState<OwnerAccessReplaced | null>(null);

  const replace = async () => {
    setWorking(true);
    setError(null);
    try {
      const attempt =
        checked ??
        (await check(async () => ({
          attemptId: await engine.checkOwnerSetupCode(folder, code),
        })));
      if (!attempt) return;
      setCode("");
      const replaced = await engine.replaceOwnerAccess(attempt.attemptId, folder);
      if (!finish(attempt.attemptId)) return;
      setDone(replaced);
      onReplaced?.(replaced);
    } catch (caught) {
      setError(caught);
      if (!(caught instanceof EngineError && tryAgain.has(caught.kind))) discard();
    } finally {
      setWorking(false);
    }
  };

  const anotherCode = () => {
    discard();
    setCode("");
    setError(null);
  };

  return {
    code,
    setCode,
    kept: checked !== null,
    working,
    error,
    setError,
    done,
    replace,
    anotherCode,
  };
}

function Replaced({ done }: { done: OwnerAccessReplaced }) {
  const name = providerName(done.register.storage.provider);
  return (
    <>
      <Notice tone="info" icon={CircleCheck}>
        {done.register.storage.provider === "amazon"
          ? "This computer has owner access again. Whether your other computers kept theirs depends on the command you ran; Your computers as owner in the register’s Settings shows which still have it."
          : "Your owner access is replaced. Setup codes made before this one no longer work."}
      </Notice>
      {done.storageProblems.length > 0 && (
        <Notice tone="warn" icon={TriangleAlert}>
          The online storage is missing safety settings: {done.storageProblems.join(", ")}. They may
          have been changed with the old access. Restore them in {name}.
        </Notice>
      )}
      {!done.membersConfirmed && (
        <Notice tone="warn" icon={TriangleAlert}>
          {name} couldn’t confirm that this access can add and remove people. It is saved anyway. If
          adding or removing someone keeps failing, the user guide explains what to check.
        </Notice>
      )}
    </>
  );
}

function OtherComputers({
  chosen,
  onChange,
}: {
  chosen: OwnerAccessMode | null;
  onChange: (mode: OwnerAccessMode) => void;
}) {
  return (
    <div className="step plain">
      <Choices<OwnerAccessMode>
        title="Your other computers"
        name="others"
        value={chosen}
        options={[
          {
            value: "add-one",
            label: "Keep their owner access",
            hint: "After this computer was ended, or to add it next to the others.",
          },
          {
            value: "replace-all",
            label: "End owner access on all of them",
            hint: "After a computer was lost or stolen, or a setup code may have leaked.",
          },
        ]}
        onChange={onChange}
      />
    </div>
  );
}

function whatTheCommandDoes(amazon: boolean, mode: OwnerAccessMode | null): string {
  if (!amazon) return "It shows a new setup code; copy all of it.";
  return mode === "add-one"
    ? "It gives this computer owner access and shows a setup code for it; your other computers keep theirs. Copy all of the code."
    : "It ends your owner access on every computer and shows a new setup code for this one; copy all of it.";
}

function NewCodeForm({
  replacing,
  codeStart,
  mode,
  problem,
}: {
  replacing: ReturnType<typeof useReplace>;
  codeStart: string;
  mode: OwnerAccessMode | null;
  problem: ReactNode;
}) {
  const { code, kept, working } = replacing;
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void replacing.replace();
      }}
    >
      {kept ? (
        <p className="muted">Register has the new setup code.</p>
      ) : (
        <SetupCodeField
          label="New setup code"
          value={code}
          onChange={replacing.setCode}
          codeStart={codeStart}
          advice="Keep it to yourself."
        />
      )}
      {problem}
      <div className="button-row">
        {kept && (
          <button
            type="button"
            className="button"
            disabled={working}
            onClick={replacing.anotherCode}
          >
            Use another code
          </button>
        )}
        <button
          type="submit"
          className="button button-primary"
          disabled={working || (!kept && !code.trim())}
        >
          {submitLabel(working, kept, mode)}
        </button>
      </div>
    </form>
  );
}

function submitLabel(working: boolean, kept: boolean, mode: OwnerAccessMode | null): string {
  if (working) return "Saving…";
  if (kept) return "Try again";
  return mode === "add-one" ? "Give this computer owner access" : "Replace owner access";
}

/** For a register that cannot be opened because this computer lost the owner's access. */
export function OwnerAccessScreen({ folder }: { folder: string }) {
  const tasks = useTasks();
  const name = folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder;
  return (
    <>
      <TopBar back={{ href: href({ screen: "registers" }), label: "Back" }} />
      <main className="page narrow">
        <h1>Replace owner access</h1>
        <p className="lead">
          This computer no longer has your owner access to {name}, so Register can’t open it.
        </p>
        <WhenToReplace />
        <section className="wizard-card" aria-label="Steps">
          <ReplaceOwnerAccess
            folder={folder}
            onReplaced={(replaced) => {
              if (replaced.storageProblems.length > 0 || !replaced.membersConfirmed) return;
              tasks.notify("Your owner access is replaced.");
              navigate({ screen: "register", registerId: replaced.register.id });
            }}
          />
        </section>
      </main>
    </>
  );
}

/** Shown instead of a failure when the storage refuses the owner's access. */
export function OwnerAccessRefused({ register }: { register: RegisterInfo }) {
  return (
    <Notice tone="problem" icon={KeyRound}>
      <p>
        The online storage refused your owner access. If you turned it off in{" "}
        {providerName(register.storage.provider)}, or it may be in someone else’s hands, replace it.
      </p>
      <a className="link-button" href={href({ screen: "settings", registerId: register.id })}>
        Replace owner access
      </a>
    </Notice>
  );
}

export function isOwnerAccessRefused(register: RegisterInfo, error: unknown): boolean {
  return register.isOwner && error instanceof EngineError && error.kind === "access-denied";
}
