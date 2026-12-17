import { CircleAlert } from "lucide-react";
import type { FileProblem } from "../engine/projectTypes";
import { fileManagerName, splitPath } from "../format";
import { Notice } from "../ui/ui";

function explain(problem: FileProblem): [what: string, fix: string] {
  switch (problem.reason) {
    case "name-not-portable":
      return [
        "Its name uses a character some computers don’t allow, such as : ? * or a dot at the end.",
        "Rename it.",
      ];
    case "differs-only-by-case":
      return [
        `Its name matches “${splitPath(problem.otherPath ?? "")[0]}” apart from capital letters or accents, which some computers treat as the same file.`,
        "Rename one of the two.",
      ];
    case "link":
      return [
        "It’s a shortcut to something outside the project, so the others wouldn’t get the real file.",
        `Copy the real file into the project folder in ${fileManagerName}, or remove the shortcut.`,
      ];
    case "unreadable":
      return [
        "It can’t be opened.",
        "Check that it isn’t locked or still being copied, then try again.",
      ];
    case "still-being-saved":
      return [
        "An app is still saving it.",
        "Wait until the app has finished saving, then try again.",
      ];
  }
}

export function ProblemList({
  problems,
  until = "Nothing is shared until they’re sorted out.",
}: {
  problems: FileProblem[];
  /** What waits for them. */
  until?: string;
}) {
  return (
    <Notice tone="problem" icon={CircleAlert}>
      <p>
        <strong>
          {problems.length === 1
            ? "One file needs your attention first."
            : `${problems.length} files need your attention first.`}
        </strong>{" "}
        {until}
      </p>
      <ul className="problem-list">
        {problems.map((problem) => {
          const [what, fix] = explain(problem);
          return (
            <li key={`${problem.reason}:${problem.path}`}>
              <span className="path">{problem.path}</span>
              <span>{what}</span>
              <span className="muted">{fix}</span>
            </li>
          );
        })}
      </ul>
    </Notice>
  );
}
