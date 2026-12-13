export interface Sample {
  at: number;
  doneBytes: number;
}

/** Content an earlier attempt already stored counts as sent at once, so the first seconds of a
 * transfer say little about its speed. */
const SETTLING_MS = 10_000;
const WINDOW_MS = 60_000;
const SHORTEST_MS = 10_000;

/** Seconds left at the speed of the last minute; undefined until that speed is known. */
export function secondsLeft(
  startedAt: number,
  samples: Sample[],
  totalBytes: number,
): number | undefined {
  const last = samples.at(-1);
  if (!last) return undefined;
  const from = Math.max(startedAt + SETTLING_MS, last.at - WINDOW_MS);
  const first = samples.find((sample) => sample.at >= from);
  if (!first || last.at - first.at < SHORTEST_MS) return undefined;
  const perMs = (last.doneBytes - first.doneBytes) / (last.at - first.at);
  if (perMs <= 0) return undefined;
  return (totalBytes - last.doneBytes) / perMs / 1000;
}

/** Samples a window older than the last minute no longer counts. */
export function recent(samples: Sample[], now: number): Sample[] {
  return samples.filter((sample) => sample.at >= now - WINDOW_MS - SHORTEST_MS);
}

/** Coarse on purpose, so the words change rarely while the speed wobbles. */
export function describeTimeLeft(seconds: number): string {
  const minutes = seconds / 60;
  if (minutes < 1) return "Less than a minute left";
  if (minutes < 90) {
    const step = minutes <= 10 ? 1 : minutes <= 30 ? 5 : 10;
    const rounded = Math.max(1, Math.round(minutes / step) * step);
    return rounded === 1 ? "About a minute left" : `About ${rounded} minutes left`;
  }
  return `About ${Math.round(minutes / 60)} hours left`;
}
