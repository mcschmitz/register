import { useId } from "react";

export function SetupCodeField({
  label,
  value,
  onChange,
  codeStart,
  advice,
}: {
  label: string;
  value: string;
  onChange: (code: string) => void;
  codeStart: string;
  /** Follows the hint at how the code starts. */
  advice: string;
}) {
  const ids = { code: useId(), hint: useId() };
  return (
    <div className="field">
      <label className="field-label" htmlFor={ids.code}>
        {label}
      </label>
      <textarea
        id={ids.code}
        rows={4}
        value={value}
        spellCheck={false}
        autoComplete="off"
        aria-describedby={ids.hint}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
      <span id={ids.hint} className="muted small">
        It starts with “{codeStart}”. {advice}
      </span>
    </div>
  );
}
