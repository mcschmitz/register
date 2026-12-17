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
