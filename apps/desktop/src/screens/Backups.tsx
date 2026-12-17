import {
  Archive,
  CircleAlert,
  FolderDown,
  FolderOpen,
  Trash2,
  type LucideIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";
import { useTasks } from "../app/tasks";
import { useEngine, useLive } from "../engine/context";
import type { RegisterInfo } from "../engine/registerTypes";
import type { Engine } from "../engine/types";
import { fileManagerName, formatFull, formatSize, formatWhen, plural } from "../format";
import { Notice, Skeleton, errorMessage } from "../ui/ui";
import type { Actions } from "./useRegisterActions";

export function Backups({ register, actions }: { register: RegisterInfo; actions: Actions }) {
  const leftOver = useLive(
    (e) => e.listLeftOver(register.id),
    `left-over:${register.id}`,
    register.id,
  );
  const projects = useLive(
    (e) => e.listProjects(register.id),
    `projects:${register.id}`,
    register.id,
  );
  const projectName = (id: string) =>
    (projects.state === "ready" && projects.data.projects.find((p) => p.id === id)?.name) ||
    "A project";

  if (leftOver.state === "error") {
    return (
      <main className="page narrow">
        <p role="alert">{errorMessage(leftOver.error)}</p>
      </main>
    );
  }
  if (leftOver.state !== "ready") {
    return (
      <main className="page narrow">
        <Skeleton lines={4} />
      </main>
    );
  }
  const { backups, staged } = leftOver.data;
  return (
    <main className="page narrow" aria-label="Backups">
      <p className="lead">
        When Register replaces or removes files that held changes nobody else has, it puts them here
        first. Nothing here is shared.
      </p>
      {backups.length === 0 ? (
        <p className="empty-note muted">There are no backups.</p>
      ) : (
        <ul className="left-over-list">
          {[...backups].reverse().map((backup) => (
            <Item
              key={backup.id}
              icon={Archive}
              title={backup.files[0]?.split(/[\\/]/)[0] ?? "Backup"}
              detail={
                <>
                  <time dateTime={backup.createdAt} title={formatFull(backup.createdAt)}>
                    {formatWhen(backup.createdAt)}
                  </time>{" "}
                  · {plural(backup.files.length, "file")} · {formatSize(backup.sizeBytes)}
                </>
              }
              onOpen={() => {
                actions.showInFileManager(backup.folder);
              }}
              remove={(engine) => engine.removeBackup(register.id, backup.id)}
              removeWarning="These files are not stored anywhere else."
            />
          ))}
        </ul>
      )}
      {staged.length > 0 && (
        <section className="detail-section">
          <h3>Unfinished downloads</h3>
          <p className="muted small">
            Files a download or update fetched before it was interrupted. Doing it again uses them;
            removing them only means they’re downloaded again.
          </p>
          <ul className="left-over-list">
            {staged.map((item) => (
              <Item
                key={item.project}
                icon={FolderDown}
                title={projectName(item.project)}
                detail={formatSize(item.sizeBytes)}
                onOpen={() => {
                  actions.showInFileManager(item.folder);
                }}
                remove={(engine) => engine.removeStaged(register.id, item.project)}
              />
            ))}
          </ul>
        </section>
      )}
    </main>
  );
}

function Item({
  icon: Icon,
  title,
  detail,
  onOpen,
  remove,
  removeWarning,
}: {
  icon: LucideIcon;
  title: string;
  detail: ReactNode;
  onOpen: () => void;
  remove: (engine: Engine) => Promise<void>;
  removeWarning?: string;
}) {
  const engine = useEngine();
  const tasks = useTasks();
  const [confirming, setConfirming] = useState(false);
  const [working, setWorking] = useState(false);
  return (
    <li className="card left-over">
      <Icon aria-hidden size={20} className="muted" />
      <div className="left-over-text">
        <strong>{title}</strong>
        <span className="muted small">{detail}</span>
        {confirming && removeWarning && (
          <Notice tone="warn" icon={CircleAlert}>
            {removeWarning}
          </Notice>
        )}
      </div>
      <div className="button-row compact">
        {!confirming && (
          <button type="button" className="button button-small button-quiet" onClick={onOpen}>
            <FolderOpen aria-hidden size={16} />
            Show in {fileManagerName}
          </button>
        )}
        {confirming && (
          <button
            type="button"
            className="button button-small"
            onClick={() => {
              setConfirming(false);
            }}
          >
            Keep
          </button>
        )}
        <button
          type="button"
          className={
            confirming
              ? "button button-small button-danger-solid"
              : "button button-small button-quiet button-danger"
          }
          disabled={working}
          aria-label={confirming ? `Remove ${title} for good` : `Remove ${title}`}
          onClick={() => {
            if (!confirming) {
              setConfirming(true);
              return;
            }
            setWorking(true);
            remove(engine).then(
              () => {
                tasks.notify(`Removed ${title}.`);
              },
              (error: unknown) => {
                setWorking(false);
                setConfirming(false);
                tasks.notify(errorMessage(error), "problem");
              },
            );
          }}
        >
          <Trash2 aria-hidden size={16} />
          {confirming ? "Remove for good" : "Remove"}
        </button>
      </div>
    </li>
  );
}
