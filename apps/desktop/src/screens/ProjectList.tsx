import { Archive, FileWarning, Trash2 } from "lucide-react";
import { href } from "../app/route";
import { useTasks } from "../app/tasks";
import type {
  ProjectList as List,
  ProjectStatus,
  ProjectSummary,
  RegisterInfo,
  UnreadableProject,
} from "../engine/types";
import { formatClock, formatDay, formatWhen } from "../format";
import { ProgressBar, StatusBadge } from "../ui/ui";
import { changingToo, primaryAction } from "./primaryAction";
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
  list,
  selected,
  inTrash,
  actions,
}: {
  register: RegisterInfo;
  list: List;
  selected?: string;
  inTrash: boolean;
  actions: Actions;
}) {
  const trashed = list.projects.filter((p) => p.status === "in-trash");

  if (inTrash) {
    return (
      <main className="list-pane" aria-label="Trash">
        <p className="muted pane-intro">
          Anyone in the register can put these projects back until they’re erased for good. Files on
          each computer stay until that person frees up the space.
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

  const live = list.projects.filter((p) => p.status !== "in-trash");
  return (
    <main className="list-pane" aria-label="Projects">
      {live.length === 0 && list.unreadable.length === 0 && (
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
      {list.unreadable.length > 0 && (
        <section className="project-group">
          <h2 className="group-title">Can’t be read</h2>
          <ul className="project-list">
            {list.unreadable.map((project) => (
              <UnreadableRow key={project.id} project={project} />
            ))}
          </ul>
        </section>
      )}
      <div className="pane-links">
        {trashed.length > 0 && (
          <a className="trash-link" href={href({ screen: "trash", registerId: register.id })}>
            <Trash2 aria-hidden size={16} />
            Trash · {trashed.length}
          </a>
        )}
        <a className="trash-link" href={href({ screen: "backups", registerId: register.id })}>
          <Archive aria-hidden size={16} />
          Backups
        </a>
      </div>
    </main>
  );
}

function UnreadableRow({ project }: { project: UnreadableProject }) {
  return (
    <li className="project-row is-unreadable">
      <div className="project-row-main">
        <span className="project-name">
          <FileWarning aria-hidden size={16} /> A project this app can’t read
        </span>
        <p className="project-meta muted">
          Its version {project.latest} can’t be read here: {project.reason}. Updating Register
          usually helps. The other projects aren’t affected.
        </p>
      </div>
    </li>
  );
}

function ProjectRow({
  register,
  project,
  selected,
  actions,
}: {
  register: RegisterInfo;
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
            ? `Moved to the trash ${formatWhen(project.trashedAt)} by ${latestByOther ? project.latest.author.name : "you"}`
            : `Version ${project.latest.number} · ${latestByOther ? project.latest.author.name : "You"} · ${formatWhen(project.latest.publishedAt ?? project.latest.createdAt)}`}
        </p>
        {project.status === "in-trash" && (
          <p className="project-meta erase-date">
            {project.erasedOn
              ? `Erased for good on ${formatDay(project.erasedOn)}`
              : `Kept until ${register.isOwner ? "you erase" : "the owner erases"} it`}
          </p>
        )}
        {project.activity.map((activity) => (
          <p key={activity.member.id} className="activity">
            <span className="activity-dot" aria-hidden />
            {activity.member.name} has been working on this since {formatClock(activity.since)}
          </p>
        ))}
        {changingToo(project) && <p className="activity-overlap">You’re changing it too.</p>}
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
