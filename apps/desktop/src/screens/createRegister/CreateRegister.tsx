import { Check } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { TopBar } from "../../app/TopBar";
import { href, navigate } from "../../app/route";
import { useAppInfo, useEngine } from "../../engine/context";
import type { SetupDetails, StorageSetup } from "../../engine/registerTypes";
import { errorMessage } from "../../ui/ui";
import { type SetupProvider, setupWords } from "../setupProviders";
import { useSetupAttempt } from "../useSetupAttempt";
import { CodeStep } from "./CodeStep";
import { DetailsStep } from "./DetailsStep";
import { OpenStep } from "./OpenStep";
import { RunStep } from "./RunStep";
import { StartStep } from "./StartStep";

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
  const [setup, setSetup] = useState<StorageSetup | null>(null);
  const steps = stepsFor(provider);
  const { checked, check, discard, finish } = useSetupAttempt<SetupDetails>();
  const [trialError, setTrialError] = useState<unknown>(null);

  useEffect(() => {
    if (trial) void check(() => engine.checkSetupCode("", null)).catch(setTrialError);
  }, [trial, check, engine]);

  function changeProvider(next: SetupProvider) {
    setProvider(next);
    setSetup(null);
    discard();
  }

  const index = steps.findIndex((s) => s.id === step);
  const to = (id: StepId) => () => {
    setStep(id);
  };

  let body: ReactNode;
  switch (step) {
    case "start":
      body = <StartStep provider={provider} onProvider={changeProvider} onNext={to("open")} />;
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
          check={(code) => check(() => engine.checkSetupCode(code, provider))}
          discard={discard}
          onBack={() => {
            discard();
            setStep("run");
          }}
          onNext={to("details")}
        />
      );
      break;
    case "details":
      body = checked ? (
        <DetailsStep
          attemptId={checked.attemptId}
          onBack={trial ? undefined : to("code")}
          onCreated={(registerId) => {
            if (!finish(checked.attemptId)) return;
            navigate({ screen: "register", registerId });
          }}
          onSetupAgain={() => {
            discard();
            setStep(setup ? "run" : "open");
          }}
          onCodeAgain={() => {
            discard();
            setStep("code");
          }}
        />
      ) : trialError ? (
        <p role="alert">{errorMessage(trialError)}</p>
      ) : null;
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
