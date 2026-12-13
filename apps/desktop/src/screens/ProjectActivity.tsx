import type { ProjectSummary } from "../engine/types";
import { formatClock } from "../format";

export function ProjectActivity({
  project,
  detailed = false,
}: {
  project: ProjectSummary;
  detailed?: boolean;
}) {
  if (project.activity.length === 0) return null;
  const changingToo =
    project.status === "local-changes" || project.status === "local-changes-and-update";
  return (
    <>
      {project.activity.map((activity) => (
        <p key={activity.member.id} className="activity">
          <span className="activity-dot" aria-hidden />
          {activity.member.name} has been working on this since {formatClock(activity.since)}{" "}
          {detailed && "and hasn’t shared it yet."}
        </p>
      ))}
      {changingToo && (
        <p className="activity-overlap">
          {detailed
            ? "You’re changing it too. Whoever shares second will be asked what to keep."
            : "You’re changing it too."}
        </p>
      )}
    </>
  );
}
