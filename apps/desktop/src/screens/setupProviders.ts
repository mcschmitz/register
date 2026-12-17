import type { SetupProvider } from "../engine/registerTypes";
import { providerName } from "../format";

export { type SetupProvider, setupProviders } from "../engine/registerTypes";

/** How the steps at a provider are worded. */
interface SetupWords {
  name: string;
  account: string;
  /** Where the owner pastes the command. */
  panel: string;
  codeStart: string;
}

export const setupWords: Record<SetupProvider, SetupWords> = {
  google: {
    name: providerName("google"),
    account: "Google account",
    panel: "the dark panel on the Google page",
    codeStart: "register-setup1-",
  },
  amazon: {
    name: providerName("amazon"),
    account: "Amazon account",
    panel: "the dark window on the Amazon page",
    codeStart: "register-setup2-",
  },
};
