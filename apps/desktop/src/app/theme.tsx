import { Monitor, Moon, Sun } from "lucide-react";
import { useState } from "react";

type Theme = "system" | "light" | "dark";

const order: Theme[] = ["system", "light", "dark"];
const icons = { system: Monitor, light: Sun, dark: Moon };
const names = { system: "Match computer", light: "Light", dark: "Dark" };

function stored(): Theme {
  try {
    const value = localStorage.getItem("theme");
    return value === "light" || value === "dark" ? value : "system";
  } catch {
    return "system";
  }
}

export function applyStoredTheme() {
  apply(stored());
}

function apply(theme: Theme) {
  if (theme === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
}

export function ThemeSwitch() {
  const [theme, setTheme] = useState(stored);
  const next = order[(order.indexOf(theme) + 1) % order.length] ?? "system";
  const Icon = icons[theme];
  return (
    <button
      type="button"
      className="icon-button"
      aria-label={`Appearance: ${names[theme]}. Switch to ${names[next]}.`}
      title={`Appearance: ${names[theme]}`}
      onClick={() => {
        apply(next);
        setTheme(next);
        try {
          localStorage.setItem("theme", next);
        } catch {
          // Not remembered; the choice still applies until the app closes.
        }
      }}
    >
      <Icon aria-hidden size={18} />
    </button>
  );
}
