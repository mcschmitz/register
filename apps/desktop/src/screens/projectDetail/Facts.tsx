import type { ProjectDetail as Detail } from "../../engine/projectTypes";
import type { RegisterInfo } from "../../engine/registerTypes";
import { formatSize, formatWhen, plural, totalCount } from "../../format";

export function Facts({ register, project }: { register: RegisterInfo; project: Detail }) {
  const latest = project.latest;
  const who = latest.author.id === register.me.id ? "You" : latest.author.name;
  const changed = project.localChanges ? totalCount(project.localChanges) : 0;
  const mine = (() => {
    switch (project.status) {
      case "up-to-date":
        return { value: `Version ${latest.number}`, note: "The same as the shared version" };
      case "update-available":
        return { value: `Version ${project.localVersion}`, note: "A newer version is waiting" };
      case "local-changes":
      case "local-changes-and-update":
        return {
          value: `Version ${project.localVersion} + your changes`,
          note: plural(changed, "changed file"),
        };
      case "not-downloaded":
        return project.existingFolder
          ? { value: "A folder of this name", note: "Not compared with the shared version yet" }
          : { value: "Not downloaded", note: `Needs ${formatSize(latest.sizeBytes)} of space` };
      case "folder-unavailable":
        return { value: "Folder unavailable", note: "Register won’t change it" };
      case "folder-missing":
        return { value: "Folder missing", note: "Nothing is shared or changed" };
      case "folder-returned":
        return {
          value: "A folder of this name",
          note: `Not compared with version ${project.localVersion} yet`,
        };
      case "in-trash":
        if (!project.folder) return { value: "Not downloaded", note: undefined };
        return changed > 0
          ? {
              value: `Version ${project.localVersion} + your changes`,
              note: `${plural(changed, "changed file")} only on this computer`,
            }
          : { value: `Version ${project.localVersion}`, note: "Stays until you free up the space" };
    }
  })();
  return (
    <dl className="facts">
      <div className="fact">
        <dt className="eyebrow">Shared version</dt>
        <dd>
          <span className="fact-value">Version {latest.number}</span>
          <span className="fact-note">
            {who} · {formatWhen(latest.publishedAt ?? latest.createdAt)}
          </span>
        </dd>
      </div>
      <div className="fact">
        <dt className="eyebrow">On this computer</dt>
        <dd>
          <span className="fact-value">{mine.value}</span>
          {mine.note && <span className="fact-note">{mine.note}</span>}
        </dd>
      </div>
    </dl>
  );
}
