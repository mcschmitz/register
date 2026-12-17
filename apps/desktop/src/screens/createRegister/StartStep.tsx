import { Check, CircleAlert, ShieldCheck } from "lucide-react";
import { useId } from "react";
import { type SetupProvider, setupProviders, setupWords } from "../setupProviders";
import { Fact, Footer } from "./wizard";

export function StartStep({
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
