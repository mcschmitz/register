import { Trash2 } from "lucide-react";
import { href } from "../app/route";
import { useTasks } from "../app/tasks";
import type { ProjectStatus, ProjectSummary, RegisterSummary } from "../engine/types";
import { daysSince, formatClock, formatWhen } from "../format";
import { ProgressBar, StatusBadge } from "../ui/ui";
import { primaryAction } from "./primaryAction";
import type { Actions } from "./RegisterScreen";

const groups: { title: string; statuses: ProjectStatus[] }[] = [
  {
    title: "Needs a look",
    statuses: ["local-changes-and-update", "update-available", "local-changes"],
  },
  { title: "Up to date", statuses: ["up-to-date"] },
  { title: "Not on this computer", statuses: ["not-downloaded"] },
];

export function ProjectList({
  register,
  projects,
  selected,
  inTrash,
  actions,
}: {
  register: RegisterSummary;
  projects: ProjectSummary[];
  selected?: string;
  inTrash: boolean;
  actions: Actions;
}) {
  const trashed = projects.filter((p) => p.status === "in-trash");

  if (inTrash) {
    return (
      <main className="list-pane" aria-label="Trash">
        <p className="muted pane-intro">
          Projects stay here for {register.trashRetentionDays} days. Anyone in the register can put
          them back.
        </p>
        {trashed.length === 0 ? (
          <p className="empty-note">The trash is empty.</p>
        ) : (
          <ul className="project-list">
            {trashed.map((project) => (
              <ProjectRow
                key={project.id}
                register={register}
                project={project}
                selected={project.id === selected}
                actions={actions}
              />
            ))}
          </ul>
        )}
      </main>
    );
  }

  const live = projects.filter((p) => p.status !== "in-trash");
  return (
    <main className="list-pane" aria-label="Projects">
      {live.length === 0 && (
        <div className="empty-note">
          <p>
            <strong>No projects yet.</strong>
          </p>
          <p className="muted">
            Put a project folder inside <span className="path">{register.folder}</span>, then choose
            “Add project”.
          </p>
        </div>
      )}
      {groups.map((group) => {
        const members = live
          .filter((p) => group.statuses.includes(p.status))
          .sort(
            (a, b) =>
              group.statuses.indexOf(a.status) - group.statuses.indexOf(b.status) ||
              b.latest.createdAt.localeCompare(a.latest.createdAt),
          );
        if (members.length === 0) return null;
        return (
          <section key={group.title} className="project-group">
            <h2 className="group-title">{group.title}</h2>
            <ul className="project-list">
              {members.map((project) => (
                <ProjectRow
                  key={project.id}
                  register={register}
                  project={project}
                  selected={project.id === selected}
                  actions={actions}
                />
              ))}
            </ul>
          </section>
        );
      })}
      {trashed.length > 0 && (
        <a className="trash-link" href={href({ screen: "trash", registerId: register.id })}>
          <Trash2 aria-hidden size={16} />
          Trash · {trashed.length}
        </a>
      )}
    </main>
  );
}

function ProjectRow({
  register,
  project,
  selected,
  actions,
}: {
  register: RegisterSummary;
  project: ProjectSummary;
  selected: boolean;
  actions: Actions;
}) {
  const { running } = useTasks();
  const task = running[project.id];
  const action = primaryAction(project, actions);
  const route =
    project.status === "in-trash"
      ? ({ screen: "trash", registerId: register.id, projectId: project.id } as const)
      : ({ screen: "register", registerId: register.id, projectId: project.id } as const);
  const others = project.activity.filter((a) => a.member.id !== register.me.id);
  const latestByOther = project.latest.author.id !== register.me.id;

  return (
    <li className={selected ? "project-row selected" : "project-row"}>
      <div className="project-row-main">
        <a
          className="stretched-link project-name"
          href={href(route)}
          aria-current={selected ? "page" : undefined}
        >
          {project.name}
        </a>
        <StatusBadge status={project.status} />
        <p className="project-meta muted">
          {project.status === "in-trash" && project.trashedAt
            ? `Moved to the trash ${formatWhen(project.trashedAt)} · removed for good in ${Math.max(0, register.trashRetentionDays - daysSince(project.trashedAt))} days`
            : `Version ${project.latest.number} · ${latestByOther ? project.latest.author.name : "You"} · ${formatWhen(project.latest.createdAt)}`}
        </p>
        {others.map((activity) => (
          <p key={activity.member.id} className="activity">
            <span className="activity-dot" aria-hidden />
            {activity.member.name} has been working on this since {formatClock(activity.since)}
          </p>
        ))}
      </div>
      <div className={task ? "project-row-action is-running" : "project-row-action"}>
        {task ? (
          <ProgressBar progress={task.progress} label={`Working on ${project.name}`} />
        ) : (
          action && (
            <button
              type="button"
              className="button button-small"
              onClick={action.run}
              aria-label={`${action.label}: ${project.name}`}
            >
              <action.icon aria-hidden size={16} />
              {action.label}
            </button>
          )
        )}
      </div>
    </li>
  );
}
