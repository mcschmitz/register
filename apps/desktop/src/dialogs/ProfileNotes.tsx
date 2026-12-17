import { AudioLines, TriangleAlert } from "lucide-react";
import type { LiveSetInfo, Warning } from "../engine/projectTypes";
import { Notice } from "../ui/ui";

function fileName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

function explain(warning: Warning): [what: string, fix: string] {
  const sample = fileName(warning.kind === "set_unreadable" ? warning.set : warning.sample);
  const set = fileName(warning.set);
  switch (warning.kind) {
    case "sample_outside_project":
      return warning.pack
        ? [
            `“${sample}” in ${set} comes from the Live Pack “${warning.pack}”.`,
            "Others need that pack installed to hear it.",
          ]
        : [
            `“${sample}” in ${set} is outside the project folder, so the others won’t get it.`,
            "In Live, choose File › Collect All and Save to copy it into the project.",
          ];
    case "sample_missing":
      return [
        `“${sample}” in ${set} is missing on this computer too, so the others won’t get it.`,
        "Find the file and put it into the project folder.",
      ];
    case "set_unreadable":
      return [`${set} couldn’t be read, so its samples weren’t checked.`, ""];
  }
}

/** What the project's profile noticed. Shown before sharing; never blocks it. */
export function ProfileNotes({
  warnings,
  liveSets,
}: {
  warnings: Warning[];
  liveSets: LiveSetInfo[];
}) {
  return (
    <>
      {warnings.length > 0 && (
        <Notice tone="warn" icon={TriangleAlert}>
          <p>
            <strong>
              {warnings.length === 1
                ? "One thing to check before you share."
                : `${warnings.length} things to check before you share.`}
            </strong>{" "}
            You can share anyway.
          </p>
          <ul className="problem-list">
            {warnings.map((warning) => {
              const [what, fix] = explain(warning);
              return (
                <li key={what}>
                  <span>{what}</span>
                  {fix && <span className="muted">{fix}</span>}
                </li>
              );
            })}
          </ul>
        </Notice>
      )}
      {liveSets.length > 0 && (
        <section className="preview-section">
          <h3>Live Sets</h3>
          <ul className="file-list">
            {liveSets.map((set) => (
              <li key={set.path} className="file">
                <AudioLines aria-hidden size={16} />
                <span className="file-name">
                  <span>{fileName(set.path)}</span>
                </span>
                <span className="file-kind muted">
                  {set.savedWith
                    ? `Saved with Live ${set.savedWith.major}.${set.savedWith.minor}.${set.savedWith.patch}`
                    : "Couldn’t be read"}
                </span>
              </li>
            ))}
          </ul>
          {liveSets.some((set) => set.savedWith) && (
            <p className="muted small">Anyone with an older Live can’t open these sets.</p>
          )}
        </section>
      )}
    </>
  );
}
