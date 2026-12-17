import type { StorageProvider } from "../engine/registerTypes";
import { providerName } from "../format";

/** The providers whose storage Register sets up. */
export type SetupProvider = Extract<StorageProvider, "google" | "amazon">;

export const setupProviders: SetupProvider[] = ["google", "amazon"];

/** How the steps at a provider are worded. */
export interface SetupWords {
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

export function wordsFor(provider: StorageProvider): SetupWords {
  return provider === "amazon" ? setupWords.amazon : setupWords.google;
}
