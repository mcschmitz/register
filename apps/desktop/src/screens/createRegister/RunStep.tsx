import { KeyRound } from "lucide-react";
import type { StorageSetup } from "../../engine/registerTypes";
import { Notice } from "../../ui/ui";
import { SetupCommand } from "../SetupCommand";
import { setupWords } from "../setupProviders";
import { Footer } from "./wizard";

export function RunStep({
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
        Copy this command, click into {setupWords[setup.provider].panel}, paste it and press Enter.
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
