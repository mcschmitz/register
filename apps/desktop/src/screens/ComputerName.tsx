import { useId, useState } from "react";
import { useAppInfo } from "../engine/context";

/** The name for this computer that the setup command gives the storage, starting from what the
 * system calls it. Empty means no name. */
export function useComputerName(): [string, (name: string) => void] {
  const { computerName } = useAppInfo();
  return useState(computerName ?? "");
}

export function ComputerNameField({
  value,
  onChange,
}: {
  value: string;
  onChange: (name: string) => void;
}) {
  const ids = { field: useId(), hint: useId() };
  return (
    <div className="field">
      <label className="field-label" htmlFor={ids.field}>
        This computer’s name
      </label>
      <input
        id={ids.field}
        value={value}
        maxLength={100}
        aria-describedby={ids.hint}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
      <span id={ids.hint} className="muted small">
        Your other computers show it in their list of your computers as owner.
      </span>
    </div>
  );
}

export function nameOrNull(name: string): string | null {
  return name.trim() || null;
}
