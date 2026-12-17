import { readFileSync } from "node:fs";

function badge(label, covered, total) {
  if (
    !Number.isSafeInteger(total) ||
    total <= 0 ||
    !Number.isSafeInteger(covered) ||
    covered < 0 ||
    covered > total
  ) {
    throw new Error(`Invalid line counts for ${label}`);
  }
  const message = `${((100 * covered) / total).toFixed(1)}%`;
  return JSON.stringify({ schemaVersion: 1, label, message, color: "4c6e5a" });
}

const core = JSON.parse(readFileSync("target/core-coverage.json", "utf8"))
  .data[0].totals.lines;
const ui = JSON.parse(
  readFileSync("target/ui-coverage/coverage-summary.json", "utf8"),
).total.lines;

console.log(`core=${badge("core coverage", core.covered, core.count)}`);
console.log(`ui=${badge("UI coverage", ui.covered, ui.total)}`);
