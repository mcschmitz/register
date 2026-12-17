import { CircleAlert, ExternalLink, ShieldAlert, ShieldCheck, TriangleAlert } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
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
  StorageSetup,
} from "../engine/registerTypes";
import { describeStorage, formatDay, plural, providerName } from "../format";
import { Notice, StorageText, errorMessage } from "../ui/ui";
import { ComputerNameField, fitsStorage, nameOrNull, useComputerName } from "./ComputerName";
import { FolderPicker } from "./FolderPicker";
import { SetupCommand } from "./SetupCommand";
import { type SetupProvider, setupProviders, setupWords } from "./setupProviders";

/** For an owner whose register is not on this computer, as after losing the one that had it. */
export function OpenOwnRegister() {
  const engine = useEngine();
  const tasks = useTasks();
  const { trial } = useAppInfo();
  const [details, setDetails] = useState<OwnedDetails | null>(null);
  const [done, setDone] = useState<OwnerAccessReplaced | null>(null);
  const opened = useRef(false);

  // The engine holds the checked code until the register opens; leaving lets go of it.
  useEffect(
    () => () => {
      if (!opened.current) void engine.forgetSetupCode();
    },
    [engine],
  );

  const onOpened = (result: OwnerAccessReplaced) => {
    opened.current = true;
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
              void engine.forgetSetupCode();
              setDetails(null);
            }}
          />
        ) : (
          <GetTheCode trial={trial} onChecked={setDetails} />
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
  onChecked,
}: {
  trial: boolean;
  onChecked: (details: OwnedDetails) => void;
}) {
  const engine = useEngine();
  const [provider, setProvider] = useState<SetupProvider>("google");
  const [chosenMode, setMode] = useState<OwnerAccessMode>("replace-all");
  const mode = provider === "amazon" ? chosenMode : "replace-all";
  const [computer, setComputer] = useComputerName();
  const named = provider === "amazon" ? nameOrNull(computer) : null;
  const [opened, setSetup] = useState<StorageSetup | null>(null);
  const [openedFor, setOpenedFor] = useState({ mode, named });
  const setup =
    opened?.provider === provider && openedFor.mode === mode && openedFor.named === named
      ? opened
      : null;
  const [code, setCode] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { code: useId(), hint: useId() };
  const words = setupWords[provider];

  const check = () => {
    setWorking(true);
    setError(null);
    engine.checkOwnedSetupCode(code).then(
      (checked) => {
        setCode("");
        onChecked(checked);
      },
      (caught: unknown) => {
        setError(caught);
        setWorking(false);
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
      <>
        <p className="muted">In this trial no setup code is needed.</p>
        {problem}
        <div className="button-row">
          <button
            type="button"
            className="button button-primary"
            disabled={working}
            onClick={check}
          >
            {working ? "Looking…" : "Look for the register"}
          </button>
        </div>
      </>
    );
  }

  return (
    <>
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
          onChange={setProvider}
        />
      </div>
      {provider === "amazon" && (
        <div className="step plain">
          <Choices<OwnerAccessMode>
            title="Your other computers"
            name="mode"
            value={chosenMode}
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
            onChange={setMode}
          />
        </div>
      )}
      <BeforeYouStart provider={provider} mode={mode} />
      <ol className="expect-list owner-access-steps">
        <li>
          <p>
            Open {words.name} and sign in with the {words.account} you set up the register with.
          </p>
          {provider === "amazon" && <ComputerNameField value={computer} onChange={setComputer} />}
          <div className="button-row">
            <button
              type="button"
              className={setup ? "button" : "button button-primary"}
              disabled={provider === "amazon" && !fitsStorage(computer)}
              onClick={() => {
                setError(null);
                engine.openOwnedRegisterSetup(provider, mode, named).then((opened) => {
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
            Copy this command, click into {words.panel}, paste it and press Enter. It finds your
            registers and asks which one if you have several.{" "}
            {mode === "replace-all" ? (
              <>
                It then names the register and waits until you type <strong>yes</strong>, and shows
                a setup code; copy all of it.
              </>
            ) : (
              "It then shows a setup code for this computer; copy all of it."
            )}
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
              if (code.trim()) check();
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
                It starts with “{words.codeStart}”. Keep it to yourself.
              </span>
            </div>
            {problem}
            <div className="button-row">
              <button
                type="submit"
                className="button button-primary"
                disabled={working || !code.trim()}
              >
                {working ? "Checking…" : "Check the code"}
              </button>
            </div>
          </form>
        </li>
      </ol>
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
  const { trial } = useAppInfo();
  const [chosen, setChosen] = useState<string | null>(null);
  const [newName, setNewName] = useState("");
  const [folder, setFolder] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { name: useId(), legend: useId() };
  const someoneNew = chosen === "new";
  const identity: IdentityChoice | null =
    chosen === null
      ? null
      : someoneNew
        ? newName.trim()
          ? { kind: "new", name: newName.trim() }
          : null
        : { kind: "known", member: chosen };

  const open = () => {
    if (!identity || !folder) return;
    setWorking(true);
    setError(null);
    engine.openAsOwner(identity, folder).then(onOpened, (caught: unknown) => {
      setError(caught);
      setWorking(false);
    });
  };

  return (
    <form
      className="steps"
      onSubmit={(event) => {
        event.preventDefault();
        open();
      }}
    >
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
      <AccessNotes
        provider={details.storage.provider}
        problems={details.storageProblems}
        confirmed={details.membersConfirmed}
      />
      <div className="step plain">
        <fieldset aria-describedby={ids.legend}>
          <legend>
            <h2>Who are you in this register?</h2>
          </legend>
          <p id={ids.legend} className="muted">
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
                    setChosen(known.member.id);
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
                  setChosen("new");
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
            <div className="field">
              <label className="field-label" htmlFor={ids.name}>
                Your name
              </label>
              <input
                id={ids.name}
                value={newName}
                autoComplete="given-name"
                onChange={(event) => {
                  setNewName(event.target.value);
                }}
              />
              <span className="muted small">Others see this next to your versions.</span>
            </div>
          )}
        </fieldset>
      </div>
      <div className="step plain">
        <h2>Choose a folder on this computer</h2>
        <p className="muted">
          Choose an empty folder or make a new one. Projects are downloaded into it when you want
          them.
        </p>
        <FolderPicker folder={folder} onChange={setFolder} />
      </div>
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
