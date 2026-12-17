import { type InputHTMLAttributes, type ReactNode, useId } from "react";

export function NameField({
  label,
  value,
  onChange,
  hint,
  ...input
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  hint?: ReactNode;
} & Pick<InputHTMLAttributes<HTMLInputElement>, "placeholder" | "autoComplete" | "disabled">) {
  const ids = { field: useId(), hint: useId() };
  return (
    <div className="field">
      <label className="field-label" htmlFor={ids.field}>
        {label}
      </label>
      <input
        id={ids.field}
        value={value}
        {...input}
        aria-describedby={hint === undefined ? undefined : ids.hint}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
      {hint !== undefined && (
        <span id={ids.hint} className="muted small">
          {hint}
        </span>
      )}
    </div>
  );
}
