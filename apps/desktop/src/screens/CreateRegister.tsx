import {
  Check,
  CircleAlert,
  Copy,
  ExternalLink,
  Folder,
  KeyRound,
  ShieldCheck,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { useAppInfo, useEngine } from "../engine/context";
import {
  EngineError,
  type SetupDetails,
  type StorageSetup,
  type TrashRetention,
} from "../engine/types";
import { describeStorage } from "../format";
import { Notice, StorageText, errorMessage } from "../ui/ui";
import { ComputerNameField, fitsStorage, nameOrNull, useComputerName } from "./ComputerName";
import { type SetupProvider, setupProviders, setupWords, wordsFor } from "./setupProviders";
import { RetentionSelect, defaultRetention } from "./trashRetention";

type StepId = "start" | "open" | "run" | "code" | "details";

function stepsFor(provider: SetupProvider): { id: StepId; title: string }[] {
  return [
    { id: "start", title: "Before you start" },
    { id: "open", title: `Open ${setupWords[provider].name}` },
    { id: "run", title: "Run the setup" },
    { id: "code", title: "Paste the setup code" },
    { id: "details", title: "Name it and choose a folder" },
  ];
}

export function CreateRegister() {
  const engine = useEngine();
  const { trial } = useAppInfo();
  const [step, setStep] = useState<StepId>(trial ? "details" : "start");
  const [provider, setProvider] = useState<SetupProvider>("google");
  const [opened, setSetup] = useState<StorageSetup | null>(null);
  const setup = opened?.provider === provider ? opened : null;
  const steps = stepsFor(provider);
  const [checked, setChecked] = useState<SetupDetails | null>(null);
  const created = useRef(false);

  // The engine holds the checked setup code until the register exists; leaving lets go of it.
  useEffect(
    () => () => {
      if (!created.current && !trial) void engine.forgetSetupCode();
    },
    [engine, trial],
  );

  const index = steps.findIndex((s) => s.id === step);
  const to = (id: StepId) => () => {
    setStep(id);
  };

  let body: ReactNode;
  switch (step) {
    case "start":
      body = <StartStep provider={provider} onProvider={setProvider} onNext={to("open")} />;
      break;
    case "open":
      body = (
        <OpenStep
          provider={provider}
          setup={setup}
          onOpened={setSetup}
          onBack={to("start")}
          onNext={to("run")}
        />
      );
      break;
    case "run":
      body = setup && <RunStep setup={setup} onBack={to("open")} onNext={to("code")} />;
      break;
    case "code":
      body = (
        <CodeStep
          provider={provider}
          checked={checked}
          onChecked={setChecked}
          onBack={to("run")}
          onNext={to("details")}
        />
      );
      break;
    case "details":
      body = (
        <DetailsStep
          checked={checked}
          onBack={trial ? undefined : to("code")}
          onCreated={(registerId) => {
            created.current = true;
            navigate({ screen: "register", registerId });
          }}
          onSetupAgain={() => {
            setChecked(null);
            setStep(setup ? "run" : "open");
          }}
          onCodeAgain={() => {
            setChecked(null);
            setStep("code");
          }}
        />
      );
      break;
  }

  return (
    <>
      <TopBar back={{ href: href({ screen: "registers" }), label: "Back" }} />
      <main className="page narrow">
        <h1>Create a register</h1>
        <p className="lead">
          A register is a set of projects you share with the same people.{" "}
          {trial
            ? "In this trial its files are kept in the trial folder on this computer."
            : "Its files are kept in online storage that you own, so only you decide who gets in."}
        </p>
        {!trial && (
          <ol className="wizard-progress" aria-label="Steps">
            {steps.map((s, i) => (
              <li
                key={s.id}
                className={i < index ? "done" : i === index ? "current" : undefined}
                aria-current={i === index ? "step" : undefined}
              >
                <span className="wizard-dot" aria-hidden>
                  {i < index ? <Check size={14} strokeWidth={3} /> : i + 1}
                </span>
                <span className="wizard-label">{s.title}</span>
              </li>
            ))}
          </ol>
        )}
        <section className="wizard-card" aria-labelledby="wizard-title">
          <h2 id="wizard-title">{trial ? "Name it and choose a folder" : steps[index]?.title}</h2>
          {body}
        </section>
      </main>
    </>
  );
}

function Footer({ onBack, children }: { onBack?: () => void; children: ReactNode }) {
  return (
    <div className="button-row wizard-footer">
      {onBack && (
        <button type="button" className="button button-quiet" onClick={onBack}>
          Back
        </button>
      )}
      {children}
    </div>
  );
}

function Fact({ icon: Icon, children }: { icon: LucideIcon; children: ReactNode }) {
  return (
    <li>
      <Icon aria-hidden size={18} />
      <span>{children}</span>
    </li>
  );
}

function StartStep({
  provider,
  onProvider,
  onNext,
}: {
  provider: SetupProvider;
  onProvider: (provider: SetupProvider) => void;
  onNext: () => void;
}) {
  const legend = useId();
  return (
    <>
      <fieldset aria-labelledby={legend}>
        <legend id={legend}>
          <h3>Where should the files be kept?</h3>
        </legend>
        <div className="choice-list">
          {setupProviders.map((option) => (
            <label key={option} className={provider === option ? "option selected" : "option"}>
              <input
                type="radio"
                name="provider"
                value={option}
                checked={provider === option}
                onChange={() => {
                  onProvider(option);
                }}
              />
              <span>
                <strong>{setupWords[option].name}</strong>
                <span className="muted small">
                  {option === "google"
                    ? "With a Google account, such as the one you use for Gmail."
                    : "With an Amazon Web Services account on the paid plan."}
                </span>
              </span>
            </label>
          ))}
        </div>
      </fieldset>
      {provider === "google" ? <GoogleStart /> : <AmazonStart />}
      <Footer>
        <button type="button" className="button button-primary" onClick={onNext}>
          Start
        </button>
      </Footer>
    </>
  );
}

function GoogleStart() {
  return (
    <>
      <p>
        Register sets up storage for you in your own Google account. You copy one command into a
        Google page and paste one code back here. It takes about ten minutes.
      </p>
      <h3>You need</h3>
      <ul className="fact-list">
        <Fact icon={Check}>A Google account. The one you use for Gmail works.</Fact>
        <Fact icon={Check}>
          A payment method, such as a card. Google asks for one even when you stay within its free
          allowance.
        </Fact>
      </ul>
      <h3>What it costs</h3>
      <p>
        Google bills you directly, at Google’s prices, not ours. In December 2026 they were about:
      </p>
      <ul className="price-list">
        <li>
          <strong>$0.02</strong> per GB each month for the space your projects take
        </li>
        <li>
          <strong>$0.12</strong> per GB that people download
        </li>
      </ul>
      <p className="muted">
        For example, 50 GB of projects that people download 50 GB of each month costs about $7 a
        month. If you choose North America as the place to keep files, a small register stays within
        Google’s free allowance of 5 GB of space and 100 GB of downloads a month.
      </p>
    </>
  );
}

function AmazonStart() {
  return (
    <>
      <p>
        Register sets up storage for you in your own Amazon Web Services account. You copy one
        command into an Amazon page and paste one code back here. It takes about ten minutes.
      </p>
      <h3>You need</h3>
      <ul className="fact-list">
        <Fact icon={Check}>
          An Amazon Web Services account and its sign-in, with a payment method such as a card.
        </Fact>
        <Fact icon={Check}>
          The account on Amazon’s paid plan. Amazon closes accounts on its free plan after six
          months and deletes what they hold, so the setup stops on one. Switching to the paid plan
          costs nothing by itself.
        </Fact>
      </ul>
      <h3>What it costs</h3>
      <p>
        Amazon bills you directly, at Amazon’s prices, not ours. In December 2026 they were about,
        for files kept in the US or Ireland:
      </p>
      <ul className="price-list">
        <li>
          <strong>$0.023</strong> per GB each month for the space your projects take
        </li>
        <li>
          <strong>$0.09</strong> per GB that people download, after the first 100 GB each month
        </li>
      </ul>
      <p className="muted">
        Frankfurt, Tokyo and Sydney cost a little more: up to $0.025 per GB of space, and from Tokyo
        and Sydney about $0.11 per GB downloaded. For example, 50 GB of projects that people
        download 50 GB of each month costs about $1.20 to $1.25 a month, plus up to about 50 cents a
        month for each person who keeps Register open all day.
      </p>
      <h3>Good to know</h3>
      <ul className="fact-list">
        <Fact icon={ShieldCheck}>
          Files that are deleted or replaced in the storage can be brought back for 7 days.
        </Fact>
        <Fact icon={CircleAlert}>
          Amazon storage keeps no record of who changed which file. Register shows who shared each
          version, but if files are changed outside Register, nothing tells you by whom.
        </Fact>
      </ul>
    </>
  );
}

function OpenStep({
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
  const [computer, setComputer] = useComputerName();
  const { name } = setupWords[provider];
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
          onClick={() => {
            setError(null);
            const named = provider === "amazon" ? nameOrNull(computer) : null;
            engine.openStorageSetup(provider, named).then(onOpened, setError);
          }}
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

function RunStep({
  setup,
  onBack,
  onNext,
}: {
  setup: StorageSetup;
  onBack: () => void;
  onNext: () => void;
}) {
  const amazon = setup.provider === "amazon";
  return (
    <>
      <p>
        Copy this command, click into {wordsFor(setup.provider).panel}, paste it and press Enter.
      </p>
      <SetupCommand command={setup.command} />
      <h3>What happens there</h3>
      <ol className="expect-list">
        <li>
          It asks where to keep your files. Type the number of the place closest to you and the
          people you share with, then press Enter.
        </li>
        {amazon ? (
          <>
            <li>
              If your account is still on Amazon’s free plan, it stops before making anything and
              says so. Switch the account to the paid plan, then paste the command again.
            </li>
            <li>After a minute it shows a long setup code. Copy all of it.</li>
          </>
        ) : (
          <>
            <li>
              If Google needs a payment method, it says so and shows a link. Open it, add one, then
              paste the command again.
            </li>
            <li>If you pay Google from more than one account, it asks which one should pay.</li>
            <li>After a minute or two it shows a long setup code. Copy all of it.</li>
          </>
        )}
      </ol>
      <Notice tone="info" icon={KeyRound}>
        Keep the setup code to yourself. Anyone who has it can reach everything in your storage.
      </Notice>
      <Footer onBack={onBack}>
        <button type="button" className="button button-primary" onClick={onNext}>
          I have the code
        </button>
      </Footer>
    </>
  );
}

function CodeStep({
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

function DetailsStep({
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

export function SetupCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="setup-command">
      <code>{command}</code>
      <button
        type="button"
        className="button button-small"
        onClick={() => {
          void navigator.clipboard.writeText(command).then(() => {
            setCopied(true);
          });
        }}
      >
        {copied ? <Check aria-hidden size={16} /> : <Copy aria-hidden size={16} />}
        {copied ? "Copied" : "Copy command"}
      </button>
    </div>
  );
}

export function FolderPicker({
  folder,
  onChange,
}: {
  folder: string | null;
  onChange: (folder: string) => void;
}) {
  const engine = useEngine();
  return (
    <div className="folder-picker">
      {folder && (
        <span className="path folder-chosen">
          <Folder aria-hidden size={16} />
          {folder}
        </span>
      )}
      <button
        type="button"
        className="button"
        onClick={() => {
          void engine.chooseFolder().then((chosen) => {
            if (chosen) onChange(chosen);
          });
        }}
      >
        {folder ? "Choose another folder…" : "Choose folder…"}
      </button>
    </div>
  );
}
