import { useId } from "react";

export function Choices<T extends string>({
  title,
  name,
  value,
  options,
  onChange,
}: {
  title: string;
  name: string;
  value: T | null;
  options: { value: T; label: string; hint: string }[];
  onChange: (value: T) => void;
}) {
  const legend = useId();
  return (
    <fieldset aria-labelledby={legend}>
      <legend id={legend}>
        <h2>{title}</h2>
      </legend>
      <div className="choice-list">
        {options.map((option) => (
          <label
            key={option.value}
            className={value === option.value ? "option selected" : "option"}
          >
            <input
              type="radio"
              name={name}
              value={option.value}
              checked={value === option.value}
              onChange={() => {
                onChange(option.value);
              }}
            />
            <span>
              <strong>{option.label}</strong>
              <span className="muted small">{option.hint}</span>
            </span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}
