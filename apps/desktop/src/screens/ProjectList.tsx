import { Archive, FileWarning, Search, Trash2 } from "lucide-react";
import { useState } from "react";
import { href } from "../app/route";
import { useTasks } from "../app/tasks";
import type {
  AddingProject,
  ProjectList as List,
  ProjectStatus,
  ProjectSummary,
  RegisterInfo,
  UnreadableProject,
} from "../engine/types";
import { formatClock, formatDay, formatWhen } from "../format";
import { ProgressBar, StatusSymbol, addingText, otherFolderName, statusText } from "../ui/ui";
import { addingStatus } from "./AddingDetail";
import { changingToo } from "./primaryAction";

const groupTitles = ["Needs a look", "Up to date", "Not on this computer"] as const;

/** Every status has to be listed here, so none can be left out of the list. */
const listedUnder: Record<ProjectStatus, (typeof groupTitles)[number] | null> = {
  "local-changes-and-update": "Needs a look",
  "update-available": "Needs a look",
  "local-changes": "Needs a look",
  "folder-unavailable": "Needs a look",
  "folder-missing": "Needs a look",
  "folder-returned": "Needs a look",
  "up-to-date": "Up to date",
  "not-downloaded": "Not on this computer",
  "in-trash": null,
};
const statusOrder = Object.keys(listedUnder);

export function ProjectList({
  register,
  list,
  selected,
  inTrash,
}: {
  register: RegisterInfo;
  list: List;
  selected?: string;
  inTrash: boolean;
}) {
  const [query, setQuery] = useState("");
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
              />
            ))}
          </ul>
        )}
      </main>
    );
  }

  const live = list.projects.filter((p) => p.status !== "in-trash");
  const needle = query.trim().toLowerCase();
  const shown = live.filter((p) => p.name.toLowerCase().includes(needle));
  const adding = list.adding.filter((a) => a.name.toLowerCase().includes(needle));
  return (
    <main className="list-pane" aria-label="Projects">
      {(live.length + list.adding.length > 0 || needle) && (
        <label className="search">
          <Search aria-hidden size={16} />
          <input
            type="search"
            aria-label="Find a project"
            placeholder="Find a project"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
            }}
          />
        </label>
      )}
      {needle && shown.length + adding.length === 0 && live.length + list.adding.length > 0 && (
        <p className="empty-note muted">No project matches “{query.trim()}”.</p>
      )}
      {live.length === 0 && list.unreadable.length === 0 && list.adding.length === 0 && (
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
      {adding.length > 0 && (
        <section className="project-group">
          <h2 className="group-title">New projects</h2>
          <ul className="project-list">
            {adding.map((project) => (
              <AddingRow
                key={project.id}
                register={register}
                adding={project}
                selected={project.id === selected}
              />
            ))}
          </ul>
        </section>
      )}
      {groupTitles.map((title) => {
        const members = shown
          .filter((p) => listedUnder[p.status] === title)
          .sort(
            (a, b) =>
              statusOrder.indexOf(a.status) - statusOrder.indexOf(b.status) ||
              b.latest.createdAt.localeCompare(a.latest.createdAt),
          );
        if (members.length === 0) return null;
        return (
          <section key={title} className="project-group">
            <h2 className="group-title">{title}</h2>
            <ul className="project-list">
              {members.map((project) => (
                <ProjectRow
                  key={project.id}
                  register={register}
                  project={project}
                  selected={project.id === selected}
                />
              ))}
            </ul>
          </section>
        );
      })}
      {list.unreadable.length > 0 && !needle && (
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

function AddingRow({
  register,
  adding,
  selected,
}: {
  register: RegisterInfo;
  adding: AddingProject;
  selected: boolean;
}) {
  const { running, failed } = useTasks();
  const task = running[adding.id];
  const status = addingStatus(task, failed[adding.id]);
  return (
    <li className={selected ? "project-row selected" : "project-row"}>
      <StatusSymbol status={status} />
      <div className="project-row-main">
        <a
          className="stretched-link project-name"
          href={href({ screen: "register", registerId: register.id, projectId: adding.id })}
          aria-current={selected ? "page" : undefined}
        >
          {adding.name}
        </a>
        <p className="project-status">{addingText[status]}</p>
        {status === "sharing-first" && (
          <ProgressBar progress={task?.progress} label={`Sharing ${adding.name}`} />
        )}
      </div>
    </li>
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
}: {
  register: RegisterInfo;
  project: ProjectSummary;
  selected: boolean;
}) {
  const { running } = useTasks();
  const task = running[project.id];
  const route =
    project.status === "in-trash"
      ? ({ screen: "trash", registerId: register.id, projectId: project.id } as const)
      : ({ screen: "register", registerId: register.id, projectId: project.id } as const);
  const latestByOther = project.latest.author.id !== register.me.id;

  return (
    <li className={selected ? "project-row selected" : "project-row"}>
      <StatusSymbol status={project.status} />
      <div className="project-row-main">
        <a
          className="stretched-link project-name"
          href={href(route)}
          aria-current={selected ? "page" : undefined}
        >
          {project.name}
        </a>
        <p className="project-status">
          {project.status === "in-trash" && project.trashedAt
            ? `Moved to the trash ${formatWhen(project.trashedAt)} by ${latestByOther ? project.latest.author.name : "you"}`
            : statusText[project.status]}
        </p>
        {otherFolderName(project) && (
          <p className="project-meta">In the folder “{otherFolderName(project)}”</p>
        )}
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
        {task && <ProgressBar progress={task.progress} label={`Working on ${project.name}`} />}
      </div>
    </li>
  );
}
