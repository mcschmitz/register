import { describe, expect, it } from "vitest";
import { describeTimeLeft, secondsLeft, type Sample } from "./timeLeft";

/** One sample a second for `seconds`, at `perSecond` bytes after a burst of `burst`. */
function steady(seconds: number, perSecond: number, burst = 0): Sample[] {
  return Array.from({ length: seconds + 1 }, (_, second) => ({
    at: second * 1000,
    doneBytes: (second === 0 ? 0 : burst) + second * perSecond,
  }));
}

describe("time left", () => {
  it("waits for a steady speed, leaving out content that was already stored", () => {
    expect(secondsLeft(0, steady(15, 1_000_000, 400_000_000), 1e9)).toBeUndefined();
    const left = secondsLeft(0, steady(30, 1_000_000, 400_000_000), 1e9);
    expect(left).toBeCloseTo(570);
  });

  it("is said in coarse steps", () => {
    expect(describeTimeLeft(40)).toBe("Less than a minute left");
    expect(describeTimeLeft(100)).toBe("About 2 minutes left");
    expect(describeTimeLeft(17 * 60)).toBe("About 15 minutes left");
    expect(describeTimeLeft(47 * 60)).toBe("About 50 minutes left");
    expect(describeTimeLeft(150 * 60)).toBe("About 3 hours left");
  });
});
