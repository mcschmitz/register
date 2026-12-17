import type { ChangeCounts } from "./engine/projectTypes";
import type { Storage } from "./engine/registerTypes";

const units = ["bytes", "KB", "MB", "GB", "TB"];

export function formatSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`;
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit++;
  }
  const digits = value < 10 ? 1 : 0;
  return `${value.toLocaleString(undefined, { maximumFractionDigits: digits })} ${units[unit] ?? ""}`;
}

const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
const clock = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });
const day = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const dayWithYear = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "short",
  year: "numeric",
});
const full = new Intl.DateTimeFormat(undefined, { dateStyle: "full", timeStyle: "short" });

export function formatWhen(iso: string, now = Date.now()): string {
  const then = new Date(iso);
  const minutes = Math.round((now - then.getTime()) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return relative.format(-minutes, "minute");
  const hours = Math.round(minutes / 60);
  if (hours < 12) return relative.format(-hours, "hour");
  const days = Math.round(hours / 24);
  if (days < 1) return `today at ${clock.format(then)}`;
  if (days < 7) return relative.format(-days, "day");
  return new Date(now).getFullYear() === then.getFullYear()
    ? day.format(then)
    : dayWithYear.format(then);
}

/** "8 Jan", or "8 Jan 2027" outside the current year. */
export function formatDay(iso: string, now = Date.now()): string {
  const then = new Date(iso);
  return new Date(now).getFullYear() === then.getFullYear()
    ? day.format(then)
    : dayWithYear.format(then);
}

export function formatClock(iso: string): string {
  return clock.format(new Date(iso));
}

export function formatFull(iso: string): string {
  return full.format(new Date(iso));
}

export function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

export function describeCounts(counts: ChangeCounts): string {
  const parts = [
    counts.added && `${counts.added} added`,
    counts.changed && `${counts.changed} changed`,
    counts.removed && `${counts.removed} removed`,
  ].filter(Boolean);
  return parts.length ? parts.join(" · ") : "No file changes";
}

export function totalCount(counts: ChangeCounts): number {
  return counts.added + counts.changed + counts.removed;
}

/** "Samples/Recorded/Take 3.wav" → ["Take 3.wav", "Samples/Recorded"] */
export function splitPath(path: string): [name: string, folder: string] {
  const slash = path.lastIndexOf("/");
  return slash < 0 ? [path, ""] : [path.slice(slash + 1), path.slice(0, slash)];
}

export const fileManagerName = /Mac/i.test(navigator.userAgent)
  ? "Finder"
  : /Win/i.test(navigator.userAgent)
    ? "File Explorer"
    : "your files";

const providerNames: Record<Storage["provider"], string> = {
  google: "Google Cloud",
  amazon: "Amazon Web Services",
  azure: "Microsoft Azure",
};

export function providerName(provider: Storage["provider"]): string {
  return providerNames[provider];
}

function serviceName(storage: Storage): string {
  return storage.host ?? providerNames[storage.provider];
}

/** A sentence about storage with the storage's name kept apart, so it can be shown exactly. */
export interface StorageWords {
  before: string;
  name: string | null;
  after: string;
}

export function storageText({ before, name, after }: StorageWords): string {
  return `${before}${name ?? ""}${after}`;
}

/** Where a register's files are kept, to finish “Its files are kept …”. */
export function describeStorage(storage: Storage, trial: boolean): StorageWords {
  if (trial) return { before: "in the trial folder on this computer", name: null, after: "" };
  const service = storage.host ? `at ${storage.host}` : `with ${providerNames[storage.provider]}`;
  return { before: `${service}, in the storage space “`, name: storage.name, after: "”" };
}

/** The same in a few words for a list or a header: “Google Cloud · studio-files”. */
export function summarizeStorage(storage: Storage, trial: boolean): StorageWords {
  if (trial) return { before: "Trial: files stay on this computer", name: null, after: "" };
  return { before: `${serviceName(storage)} · `, name: storage.name, after: "" };
}
