import { CircleAlert, ShieldAlert, ShieldCheck, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import { useAppInfo, useEngine } from "../engine/context";
import type {
  IdentityChoice,
  OwnedDetails,
  OwnerAccessMode,
  OwnerAccessReplaced,
  StorageProvider,
} from "../engine/registerTypes";
import { describeStorage, formatDay, plural, providerName } from "../format";
import { NameField } from "../ui/NameField";
import { Notice, StorageText, errorMessage } from "../ui/ui";
import { useSubmit } from "../ui/useSubmit";
import { FolderPicker } from "./FolderPicker";
import { NoCodeInTrial, OwnerAccessSteps } from "./OwnerAccessSteps";
import { SetupCodeField } from "./SetupCodeField";
import { type SetupProvider, setupProviders, setupWords } from "./setupProviders";

/** For an owner whose register is not on this computer, as after losing the one that had it. */
export function OpenOwnRegister() {
  const engine = useEngine();
  const tasks = useTasks();
  const { trial } = useAppInfo();
  const [details, setDetails] = useState<OwnedDetails | null>(null);
  const [done, setDone] = useState<OwnerAccessReplaced | null>(null);
  const active = useRef<{ id?: number } | null>(null);

  useEffect(
    () => () => {
      const id = active.current?.id;
      active.current = null;
      if (id !== undefined) void engine.forgetOwnedCheck(id);
    },
    [engine],
  );

  const check = async (code: string) => {
    const attempt: { id?: number } = {};
    active.current = attempt;
    const id = await engine.beginOwnedCheck(code);
    if (active.current !== attempt) {
      void engine.forgetOwnedCheck(id);
      return;
    }
    attempt.id = id;
    const checked = await engine.checkOwnedSetupCode(id);
    if (active.current === attempt) setDetails(checked);
  };

  const onOpened = (result: OwnerAccessReplaced) => {
    if (active.current?.id !== details?.checkId) return;
    active.current = null;
    if (result.storageProblems.length > 0 || !result.membersConfirmed) {
      setDone(result);
      return;
    }
    tasks.notify(`${result.register.name} is open on this computer.`);
    navigate({ screen: "register", registerId: result.register.id });
  };

  return (
    <>
      <TopBar back={{ href: href({ screen: "registers" }), label: "Back" }} />
      <main className="page narrow">
        <h1>Open a register you own</h1>
        <p className="lead">
          For a register you set up that isn’t on this computer, for example because the computer
          that had it was lost. Register gets it back from your online storage; nothing from the old
          computer is needed.
        </p>
        {done ? (
          <Opened result={done} />
        ) : details ? (
          <ChooseAndOpen
            details={details}
            onOpened={onOpened}
            onAnotherCode={() => {
              active.current = null;
              void engine.forgetOwnedCheck(details.checkId);
              setDetails(null);
            }}
          />
        ) : (
          <GetTheCode trial={trial} checkCode={check} />
        )}
      </main>
    </>
  );
}

function BeforeYouStart({ provider, mode }: { provider: SetupProvider; mode: OwnerAccessMode }) {
  return (
    <Notice tone="warn" icon={ShieldAlert}>
      <p>
        <strong>
          Only paste a setup code you made yourself, in your own {setupWords[provider].account}.
        </strong>{" "}
        A setup code is your owner access: whoever has one can open your register as its owner. A
        code someone else sent you can lead you into their storage, and what you share there is
        theirs.
      </p>
      <p>
        {mode === "replace-all"
          ? "Making the code ends your owner access on every other computer. Afterwards only this computer works as the owner."
          : "Your other computers keep their owner access. If one of them is lost or may be in someone else’s hands, choose to end it instead."}
      </p>
    </Notice>
  );
}

export function Choices<T extends string>({
  title,
  name,
  value,
  options,
  onChange,
}: {
  title: string;
  name: string;
  value: T | null;
  options: { value: T; label: string; hint: string }[];
  onChange: (value: T) => void;
}) {
  const legend = useId();
  return (
    <fieldset aria-labelledby={legend}>
      <legend id={legend}>
        <h2>{title}</h2>
      </legend>
      <div className="choice-list">
        {options.map((option) => (
          <label
            key={option.value}
            className={value === option.value ? "option selected" : "option"}
          >
            <input
              type="radio"
              name={name}
              value={option.value}
              checked={value === option.value}
              onChange={() => {
                onChange(option.value);
              }}
            />
            <span>
              <strong>{option.label}</strong>
              <span className="muted small">{option.hint}</span>
            </span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

function GetTheCode({
  trial,
  checkCode,
}: {
  trial: boolean;
  checkCode: (code: string) => Promise<void>;
}) {
  const engine = useEngine();
  const [provider, setProvider] = useState<SetupProvider>("google");
  const [chosenMode, setMode] = useState<OwnerAccessMode>("replace-all");
  const mode = provider === "amazon" ? chosenMode : "replace-all";
  const [code, setCode] = useState("");
  const { working, error, setError, submit } = useSubmit();

  const check = () => {
    submit(
      () => checkCode(code),
      () => {
        setCode("");
      },
    );
  };

  const problem = error !== null && (
    <Notice tone="problem" icon={CircleAlert}>
      {errorMessage(error)}
    </Notice>
  );

  if (trial) {
    return (
      <NoCodeInTrial
        problem={problem}
        working={working}
        label="Look for the register"
        workingLabel="Looking…"
        onClick={check}
      />
    );
  }

  return (
    <>
      <WhereKept provider={provider} onChange={setProvider} />
      {provider === "amazon" && <OtherComputers mode={chosenMode} onChange={setMode} />}
      <BeforeYouStart provider={provider} mode={mode} />
      <OwnerAccessSteps
        provider={provider}
        madeWith="you set up the register with"
        mode={mode}
        open={(opening, computer) => engine.openOwnedRegisterSetup(provider, opening, computer)}
        onError={setError}
        runs={<WhatTheCommandDoes mode={mode} />}
      >
        <CodeForm
          code={code}
          onCode={setCode}
          codeStart={setupWords[provider].codeStart}
          working={working}
          problem={problem}
          onCheck={check}
        />
      </OwnerAccessSteps>
    </>
  );
}

function CodeForm({
  code,
  onCode,
  codeStart,
  working,
  problem,
  onCheck,
}: {
  code: string;
  onCode: (code: string) => void;
  codeStart: string;
  working: boolean;
  problem: ReactNode;
  onCheck: () => void;
}) {
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (code.trim()) onCheck();
      }}
    >
      <SetupCodeField
        label="Setup code"
        value={code}
        onChange={onCode}
        codeStart={codeStart}
        advice="Keep it to yourself."
      />
      {problem}
      <div className="button-row">
        <button type="submit" className="button button-primary" disabled={working || !code.trim()}>
          {working ? "Checking…" : "Check the code"}
        </button>
      </div>
    </form>
  );
}

function WhereKept({
  provider,
  onChange,
}: {
  provider: SetupProvider;
  onChange: (provider: SetupProvider) => void;
}) {
  return (
    <div className="step plain">
      <Choices<SetupProvider>
        title="Where are its files kept?"
        name="provider"
        value={provider}
        options={setupProviders.map((option) => ({
          value: option,
          label: setupWords[option].name,
          hint: `In your own ${setupWords[option].account}.`,
        }))}
        onChange={onChange}
      />
    </div>
  );
}

function OtherComputers({
  mode,
  onChange,
}: {
  mode: OwnerAccessMode;
  onChange: (mode: OwnerAccessMode) => void;
}) {
  return (
    <div className="step plain">
      <Choices<OwnerAccessMode>
        title="Your other computers"
        name="mode"
        value={mode}
        options={[
          {
            value: "replace-all",
            label: "End their owner access",
            hint: "For a lost computer, or one that may be in someone else’s hands.",
          },
          {
            value: "add-one",
            label: "Keep their owner access",
            hint: "This computer gets owner access too.",
          },
        ]}
        onChange={onChange}
      />
    </div>
  );
}

function WhatTheCommandDoes({ mode }: { mode: OwnerAccessMode }) {
  return (
    <>
      It finds your registers and asks which one if you have several.{" "}
      {mode === "replace-all" ? (
        <>
          It then names the register and waits until you type <strong>yes</strong>, and shows a
          setup code; copy all of it.
        </>
      ) : (
        "It then shows a setup code for this computer; copy all of it."
      )}
    </>
  );
}

function ChooseAndOpen({
  details,
  onOpened,
  onAnotherCode,
}: {
  details: OwnedDetails;
  onOpened: (result: OwnerAccessReplaced) => void;
  onAnotherCode: () => void;
}) {
  const engine = useEngine();
  const [chosen, setChosen] = useState<string | null>(null);
  const [newName, setNewName] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const { working, error, submit } = useSubmit();
  const identity = identityOf(chosen, newName);

  const open = () => {
    if (!identity || !folder) return;
    submit(() => engine.openAsOwner(details.checkId, identity, folder), onOpened);
  };

  return (
    <form
      className="steps"
      onSubmit={(event) => {
        event.preventDefault();
        open();
      }}
    >
      <WhereThisCodeLeads details={details} />
      <AccessNotes
        provider={details.storage.provider}
        problems={details.storageProblems}
        confirmed={details.membersConfirmed}
      />
      <WhoAreYou
        details={details}
        chosen={chosen}
        onChosen={setChosen}
        newName={newName}
        onNewName={setNewName}
      />
      <FolderStep
        folder={folder}
        onChange={setFolder}
        needsPendingFolder={details.needsPendingFolder}
      />
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
      <div className="button-row">
        <button type="button" className="button" disabled={working} onClick={onAnotherCode}>
          Use another code
        </button>
        <button
          type="submit"
          className="button button-primary"
          disabled={!identity || !folder || working}
        >
          {working ? "Opening…" : `Open ${details.registerName}`}
        </button>
      </div>
    </form>
  );
}

function FolderStep({
  folder,
  onChange,
  needsPendingFolder,
}: {
  folder: string | null;
  onChange: (folder: string) => void;
  needsPendingFolder: boolean;
}) {
  return (
    <div className="step plain">
      <h2>Choose a folder on this computer</h2>
      <p className="muted">
        {needsPendingFolder
          ? "This computer already has access. To finish opening the register, choose the same folder you chose last time."
          : "Choose an empty folder or make a new one. Projects are downloaded into it when you want them."}
      </p>
      <FolderPicker folder={folder} onChange={onChange} />
    </div>
  );
}

/** `chosen` is a member's id, or "new" for someone new, who needs a name. */
function identityOf(chosen: string | null, newName: string): IdentityChoice | null {
  if (chosen === null) return null;
  if (chosen !== "new") return { kind: "known", member: chosen };
  return newName.trim() ? { kind: "new", name: newName.trim() } : null;
}

function WhereThisCodeLeads({ details }: { details: OwnedDetails }) {
  const { trial } = useAppInfo();
  return (
    <section className="card invite-details" aria-label="Where this code leads">
      <ShieldCheck aria-hidden size={22} />
      <div>
        <p>
          This code opens <strong>{details.registerName}</strong> as its owner.
        </p>
        <p className="muted">
          Its files are kept <StorageText words={describeStorage(details.storage, trial)} />.
        </p>
        <p className="muted small">
          Go on only if this is your register and you made the code yourself.
        </p>
      </div>
    </section>
  );
}

function WhoAreYou({
  details,
  chosen,
  onChosen,
  newName,
  onNewName,
}: {
  details: OwnedDetails;
  chosen: string | null;
  onChosen: (chosen: string) => void;
  newName: string;
  onNewName: (name: string) => void;
}) {
  const legend = useId();
  const someoneNew = chosen === "new";
  return (
    <div className="step plain">
      <fieldset aria-describedby={legend}>
        <legend>
          <h2>Who are you in this register?</h2>
        </legend>
        <p id={legend} className="muted">
          Choose your own name, so the versions you shared stay yours.
        </p>
        <div className="choice-list">
          {details.identities.map((known) => (
            <label
              key={known.member.id}
              className={chosen === known.member.id ? "option selected" : "option"}
            >
              <input
                type="radio"
                name="identity"
                value={known.member.id}
                checked={chosen === known.member.id}
                onChange={() => {
                  onChosen(known.member.id);
                }}
              />
              <span>
                <strong>{known.member.name}</strong>
                <span className="muted small">
                  {plural(known.versions, "version")}, the last on {formatDay(known.lastShared)}
                </span>
              </span>
            </label>
          ))}
          <label className={someoneNew ? "option selected" : "option"}>
            <input
              type="radio"
              name="identity"
              value="new"
              checked={someoneNew}
              onChange={() => {
                onChosen("new");
              }}
            />
            <span>
              <strong>Someone new</strong>
              <span className="muted small">
                Your earlier versions keep the name they were shared under.
              </span>
            </span>
          </label>
        </div>
        {someoneNew && (
          <NameField
            label="Your name"
            value={newName}
            autoComplete="given-name"
            onChange={onNewName}
            hint="Others see this next to your versions."
          />
        )}
      </fieldset>
    </div>
  );
}

function AccessNotes({
  provider,
  problems,
  confirmed,
}: {
  provider: StorageProvider;
  problems: string[];
  confirmed: boolean;
}) {
  const name = providerName(provider);
  return (
    <>
      {problems.length > 0 && (
        <Notice tone="warn" icon={TriangleAlert}>
          The online storage is missing safety settings: {problems.join(", ")}. Restore them in{" "}
          {name}.
        </Notice>
      )}
      {!confirmed && (
        <Notice tone="warn" icon={TriangleAlert}>
          {name} couldn’t confirm that this access can add and remove people. It is used anyway. If
          adding or removing someone keeps failing, the user guide explains what to check.
        </Notice>
      )}
    </>
  );
}

function Opened({ result }: { result: OwnerAccessReplaced }) {
  return (
    <>
      <Notice tone="info" icon={ShieldCheck}>
        {result.register.name} is open on this computer, with you as its owner.
      </Notice>
      <AccessNotes
        provider={result.register.storage.provider}
        problems={result.storageProblems}
        confirmed={result.membersConfirmed}
      />
      <div className="button-row">
        <a
          className="button button-primary"
          href={href({ screen: "register", registerId: result.register.id })}
        >
          Go to {result.register.name}
        </a>
      </div>
    </>
  );
}
