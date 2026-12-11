import { useId } from "react";

/** The note that goes with a version, prefilled with a sensible default. */
export function NoteField({
  label,
  value,
  disabled = false,
  onChange,
}: {
  label: string;
  value: string;
  disabled?: boolean;
  onChange: (value: string) => void;
}) {
  const id = useId();
  return (
    <div className="field">
      <label className="field-label" htmlFor={id}>
        {label}
      </label>
      <input
        id={id}
        type="text"
        value={value}
        disabled={disabled}
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
      <span className="muted small">Shown next to the version, so everyone knows why.</span>
    </div>
  );
}
