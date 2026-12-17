import type { TrashRetention } from "../engine/registerTypes";

const presets: { value: string; label: string }[] = [
  { value: "7", label: "1 week" },
  { value: "14", label: "2 weeks" },
  { value: "30", label: "30 days" },
  { value: "90", label: "3 months" },
  { value: "180", label: "6 months" },
  { value: "365", label: "1 year" },
  { value: "never", label: "Never erase automatically" },
];

export const defaultRetention: TrashRetention = { days: 30 };

function toValue(retention: TrashRetention): string {
  return retention === "never" ? "never" : String(retention.days);
}

function fromValue(value: string): TrashRetention {
  return value === "never" ? "never" : { days: Number(value) };
}

/** "30 days", "1 year"; for "never" the caller says what happens instead. */
export function describeRetention(retention: TrashRetention): string {
  const preset = presets.find((p) => p.value === toValue(retention));
  if (preset) return preset.label;
  return retention === "never" ? "never" : `${retention.days} days`;
}

export function RetentionSelect({
  id,
  value,
  onChange,
  disabled,
  describedBy,
}: {
  id: string;
  value: TrashRetention;
  onChange: (retention: TrashRetention) => void;
  disabled?: boolean;
  describedBy?: string;
}) {
  const current = toValue(value);
  const options = presets.some((p) => p.value === current)
    ? presets
    : [{ value: current, label: describeRetention(value) }, ...presets];
  return (
    <select
      id={id}
      value={current}
      disabled={disabled}
      aria-describedby={describedBy}
      onChange={(event) => {
        onChange(fromValue(event.target.value));
      }}
    >
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </select>
  );
}
