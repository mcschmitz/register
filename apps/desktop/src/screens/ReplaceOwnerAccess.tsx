import { CircleAlert, CircleCheck, ExternalLink, KeyRound, TriangleAlert } from "lucide-react";
import { useEffect, useId, useState } from "react";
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
import { ComputerNameField, fitsStorage, nameOrNull, useComputerName } from "./ComputerName";
import { SetupCommand } from "./SetupCommand";
import { Choices } from "./OpenOwnRegister";
import { wordsFor } from "./setupProviders";

export function WhenToReplace() {
  return (
    <p>
      Use this when your owner access may be in someone else’s hands, for example after losing a
      computer, or when Register says it stopped working. You make a new setup code where your files
      are kept, which turns off every older one, and paste it here. Your projects and the people you
      share with stay as they are.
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
  const [computer, setComputer] = useComputerName();
  const amazon = steps?.provider === "amazon";
  const mode = amazon ? chosen : "replace-all";
  const named = amazon ? nameOrNull(computer) : null;
  const [opened, setSetup] = useState<StorageSetup | null>(null);
  const [openedFor, setOpenedFor] = useState({ mode, named });
  const setup = openedFor.mode === mode && openedFor.named === named ? opened : null;
  const [code, setCode] = useState("");
  const [kept, setKept] = useState(false);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [done, setDone] = useState<OwnerAccessReplaced | null>(null);
  const ids = { code: useId(), hint: useId() };

  useEffect(() => {
    if (!trial) engine.ownerAccessSteps(folder).then(setSteps, setError);
  }, [engine, folder, trial]);

  // The engine holds a checked code until the access is replaced; leaving lets go of it.
  useEffect(
    () => () => {
      if (!trial) void engine.forgetSetupCode();
    },
    [engine, trial],
  );

  if (done) {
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
            The online storage is missing safety settings: {done.storageProblems.join(", ")}. They
            may have been changed with the old access. Restore them in {name}.
          </Notice>
        )}
        {!done.membersConfirmed && (
          <Notice tone="warn" icon={TriangleAlert}>
            {name} couldn’t confirm that this access can add and remove people. It is saved anyway.
            If adding or removing someone keeps failing, the user guide explains what to check.
          </Notice>
        )}
      </>
    );
  }

  const replace = async () => {
    setWorking(true);
    setError(null);
    try {
      if (!trial && !kept) {
        await engine.checkOwnerSetupCode(folder, code);
        setCode("");
        setKept(true);
      }
      const replaced = await engine.replaceOwnerAccess(folder);
      setDone(replaced);
      onReplaced?.(replaced);
    } catch (caught) {
      setError(caught);
      if (!(caught instanceof EngineError && tryAgain.has(caught.kind))) {
        setKept(false);
      }
    } finally {
      setWorking(false);
    }
  };

  const problem = error !== null && (
    <Notice tone="problem" icon={CircleAlert}>
      {errorMessage(error)}
    </Notice>
  );

  if (trial) {
    return (
      <>
        <p className="muted">In this trial no setup code is needed.</p>
        {problem}
        <div className="button-row">
          <button
            type="button"
            className="button button-primary"
            disabled={working}
            onClick={() => void replace()}
          >
            {working ? "Replacing…" : "Replace owner access"}
          </button>
        </div>
      </>
    );
  }

  if (!steps) return problem || null;
  const words = wordsFor(steps.provider);

  return (
    <>
      {amazon && (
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
            onChange={setChosen}
          />
        </div>
      )}
      <ol className="expect-list owner-access-steps">
        <li>
          <p>
            Open {words.name} and sign in with the {words.account} you created this register with.
          </p>
          {amazon && <ComputerNameField value={computer} onChange={setComputer} />}
          <div className="button-row">
            <button
              type="button"
              className={setup ? "button" : "button button-primary"}
              disabled={mode === null || (amazon && !fitsStorage(computer))}
              onClick={() => {
                if (mode === null) return;
                setError(null);
                engine.openOwnerAccessSetup(folder, mode, named).then((opened) => {
                  setOpenedFor({ mode, named });
                  setSetup(opened);
                }, setError);
              }}
            >
              <ExternalLink aria-hidden size={18} />
              {setup ? "Open it again" : `Open ${words.name}`}
            </button>
          </div>
        </li>
        <li>
          <p>
            Copy this command, click into {words.panel}, paste it and press Enter.{" "}
            {!amazon
              ? "It shows a new setup code; copy all of it."
              : mode === "add-one"
                ? "It gives this computer owner access and shows a setup code for it; your other computers keep theirs. Copy all of the code."
                : "It ends your owner access on every computer and shows a new setup code for this one; copy all of it."}
          </p>
          {setup ? (
            <SetupCommand command={setup.command} />
          ) : (
            <p className="muted small">The command appears here once {words.name} is open.</p>
          )}
        </li>
        <li>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              void replace();
            }}
          >
            {kept ? (
              <p className="muted">Register has the new setup code.</p>
            ) : (
              <div className="field">
                <label className="field-label" htmlFor={ids.code}>
                  New setup code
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
                  It starts with “{words.codeStart}”. Keep it to yourself.
                </span>
              </div>
            )}
            {problem}
            <div className="button-row">
              {kept && (
                <button
                  type="button"
                  className="button"
                  disabled={working}
                  onClick={() => {
                    void engine.forgetSetupCode();
                    setKept(false);
                    setError(null);
                  }}
                >
                  Use another code
                </button>
              )}
              <button
                type="submit"
                className="button button-primary"
                disabled={working || (!kept && !code.trim())}
              >
                {working
                  ? "Saving…"
                  : kept
                    ? "Try again"
                    : mode === "add-one"
                      ? "Give this computer owner access"
                      : "Replace owner access"}
              </button>
            </div>
          </form>
        </li>
      </ol>
    </>
  );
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
