import { CircleAlert, HardDrive, Trash2 } from "lucide-react";
import { useId, useState } from "react";
import { useTasks } from "../app/tasks";
import { useAppInfo, useEngine, useLive } from "../engine/context";
import type { RegisterInfo, StorageUsage, TrashRetention } from "../engine/types";
import { describeStorage, formatSize, plural } from "../format";
import { Notice, Skeleton, errorMessage } from "../ui/ui";
import { RetentionSelect, describeRetention } from "./trashRetention";

export function Settings({ register }: { register: RegisterInfo }) {
  const { trial } = useAppInfo();
  return (
    <main className="page narrow settings" aria-label="Settings">
      <section className="settings-section">
        <h2>
          <Trash2 aria-hidden size={18} /> Trash
        </h2>
        <TrashSettings register={register} />
      </section>
      <section className="settings-section">
        <h2>
          <HardDrive aria-hidden size={18} /> Space used online
        </h2>
        <p className="muted">Its files are kept {describeStorage(register.storage, trial)}.</p>
        <Usage register={register} />
      </section>
    </main>
  );
}

function TrashSettings({ register }: { register: RegisterInfo }) {
  const engine = useEngine();
  const tasks = useTasks();
  const [saved, setSaved] = useState(0);
  const current = useLive(
    (e) => e.trashRetention(register.id),
    `retention:${register.id}:${saved}`,
  );
  const [choice, setChoice] = useState<TrashRetention | null>(null);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ids = { select: useId(), hint: useId() };

  if (current.state === "loading") return <Skeleton lines={1} />;
  if (current.state === "error") {
    return (
      <Notice tone="problem" icon={CircleAlert}>
        {errorMessage(current.error)}
      </Notice>
    );
  }
  const value = current.data;
  if (!register.isOwner) {
    return (
      <p>
        {value === "never"
          ? "Projects stay in the trash until the owner erases them."
          : `Projects stay in the trash for ${describeRetention(value)}, then they’re erased for good.`}{" "}
        <span className="muted">Only the owner can change this.</span>
      </p>
    );
  }
  const shown = choice ?? value;
  const changed = JSON.stringify(shown) !== JSON.stringify(value);
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        setWorking(true);
        setError(null);
        engine.setTrashRetention(register.id, shown).then(
          () => {
            setWorking(false);
            setChoice(null);
            setSaved((n) => n + 1);
            tasks.notify("Saved. Dates in the trash now follow the new setting.");
          },
          (caught: unknown) => {
            setError(caught);
            setWorking(false);
          },
        );
      }}
    >
      <div className="field">
        <label className="field-label" htmlFor={ids.select}>
          Keep projects in the trash for
        </label>
        <div className="inline-field">
          <RetentionSelect
            id={ids.select}
            value={shown}
            disabled={working}
            describedBy={ids.hint}
            onChange={setChoice}
          />
          <button type="submit" className="button button-primary" disabled={!changed || working}>
            {working ? "Saving…" : "Save"}
          </button>
        </div>
        <span id={ids.hint} className="muted small">
          {shown === "never"
            ? "Projects stay in the trash until you erase them yourself."
            : "After that they’re erased for good for everyone and their space is freed."}{" "}
          It applies to projects already in the trash too.
        </span>
      </div>
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
    </form>
  );
}

function Usage({ register }: { register: RegisterInfo }) {
  const usage = useLive((e) => e.storageUsage(register.id), `usage:${register.id}`, register.id);
  if (usage.state === "loading") return <Skeleton lines={3} />;
  if (usage.state === "error") {
    return (
      <Notice tone="problem" icon={CircleAlert}>
        {errorMessage(usage.error)}
      </Notice>
    );
  }
  return <UsageTable usage={usage.data} />;
}

function UsageTable({ usage }: { usage: StorageUsage }) {
  const largest = Math.max(1, ...usage.projects.map((p) => p.sizeBytes));
  const projects = [...usage.projects].sort((a, b) => b.sizeBytes - a.sizeBytes);
  return (
    <>
      <p className="usage-total">
        <strong>{formatSize(usage.totalBytes)}</strong> in total
      </p>
      {projects.length === 0 ? (
        <p className="muted">No projects yet.</p>
      ) : (
        <ul className="usage-list">
          {projects.map((p) => (
            <li key={p.id} className="usage-row">
              <span className="usage-name">
                {p.name}
                {p.inTrash && <span className="tag">In the trash</span>}
              </span>
              <span className="muted small">{plural(p.versions, "version")}</span>
              <span className="usage-size">{formatSize(p.sizeBytes)}</span>
              <span className="usage-bar" aria-hidden>
                <span style={{ width: `${(p.sizeBytes / largest) * 100}%` }} />
              </span>
            </li>
          ))}
        </ul>
      )}
      {(usage.unfinishedBytes > 0 || usage.erasingBytes > 0) && (
        <ul className="usage-extra muted small">
          {usage.unfinishedBytes > 0 && (
            <li>{formatSize(usage.unfinishedBytes)} from shares that didn’t finish.</li>
          )}
          {usage.erasingBytes > 0 && (
            <li>
              {formatSize(usage.erasingBytes)} recently erased, kept for a week in case someone’s
              app still needs it.
            </li>
          )}
        </ul>
      )}
      <p className="muted small">
        Files that several projects share are stored once but counted in each of them.
      </p>
    </>
  );
}
