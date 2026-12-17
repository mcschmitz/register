import { type InputHTMLAttributes, type ReactNode, useId } from "react";

export function NameField({
  label,
  value,
  onChange,
  hint,
  linkHint = false,
  ...input
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  hint?: ReactNode;
  /** Makes the hint the field's description, which screen readers read out with it. */
  linkHint?: boolean;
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
        aria-describedby={linkHint ? ids.hint : undefined}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
      {hint !== undefined && (
        <span id={linkHint ? ids.hint : undefined} className="muted small">
          {hint}
        </span>
      )}
    </div>
  );
}
