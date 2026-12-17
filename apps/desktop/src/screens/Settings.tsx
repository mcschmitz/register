import { Bell, CircleAlert, HardDrive, KeyRound, Laptop, Trash2 } from "lucide-react";
import { useId, useState } from "react";
import { useTasks } from "../app/tasks";
import { useAppInfo, useEngine, useLive } from "../engine/context";
import type { StorageUsage } from "../engine/projectTypes";
import type { RegisterInfo, TrashRetention } from "../engine/registerTypes";
import type { NotificationSettings } from "../engine/types";
import { describeStorage, formatSize, plural } from "../format";
import { Notice, Skeleton, StorageText, errorMessage } from "../ui/ui";
import { AboutApp } from "./AboutApp";
import { OwnerComputers } from "./OwnerComputers";
import { ReplaceOwnerAccess, WhenToReplace } from "./ReplaceOwnerAccess";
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
        <p className="muted">
          Its files are kept <StorageText words={describeStorage(register.storage, trial)} />.
        </p>
        <Usage register={register} />
      </section>
      <section className="settings-section">
        <h2>
          <Bell aria-hidden size={18} /> Notifications on this computer
        </h2>
        <NotificationChoice />
      </section>
      {register.isOwner && !trial && (
        <section className="settings-section" id="owner-computers">
          <h2>
            <Laptop aria-hidden size={18} /> Your computers as owner
          </h2>
          <OwnerComputers register={register} />
        </section>
      )}
      {register.isOwner && (
        <section className="settings-section" id="owner-access">
          <h2>
            <KeyRound aria-hidden size={18} /> Owner access
          </h2>
          <OwnerAccess register={register} />
        </section>
      )}
      <AboutApp />
    </main>
  );
}

function OwnerAccess({ register }: { register: RegisterInfo }) {
  const [replacing, setReplacing] = useState(false);
  return (
    <>
      <WhenToReplace />
      {replacing ? (
        <ReplaceOwnerAccess folder={register.folder} />
      ) : (
        <div className="button-row">
          <button
            type="button"
            className="button"
            onClick={() => {
              setReplacing(true);
            }}
          >
            Replace owner access…
          </button>
        </div>
      )}
    </>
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
            tasks.notify("Saved. It applies to projects moved to the trash from now on.");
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
          It applies to projects moved to the trash from now on; those already there keep their
          date.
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

function NotificationChoice() {
  const engine = useEngine();
  const loaded = useLive((e) => e.notificationSettings(), "notifications");
  const [changed, setChanged] = useState<NotificationSettings | null>(null);
  const [error, setError] = useState<unknown>(null);
  const hint = useId();

  if (loaded.state === "loading") return <Skeleton lines={1} />;
  const settings = changed ?? (loaded.state === "ready" ? loaded.data : null);
  if (!settings) {
    return (
      <Notice tone="problem" icon={CircleAlert}>
        {errorMessage(loaded.state === "error" ? loaded.error : null)}
      </Notice>
    );
  }
  return (
    <>
      <label className="check-option">
        <input
          type="checkbox"
          checked={settings.enabled}
          aria-describedby={hint}
          onChange={(event) => {
            setError(null);
            engine.setNotifications(event.target.checked).then(setChanged, setError);
          }}
        />
        <span>
          <strong>Notify me while Register is in the background</strong>
          <span id={hint} className="muted small">
            When someone shares a new version of a project on this computer, and when you start
            changing a project someone else is already changing. Register’s window always shows them
            too. This applies to every register on this computer.
          </span>
        </span>
      </label>
      {settings.enabled && settings.blocked && (
        <Notice tone="info" icon={Bell}>
          This computer doesn’t let Register show notifications, so you’ll see them in Register’s
          window only. You can allow them in the system settings.
        </Notice>
      )}
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
    </>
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
      <p className="muted small">Erasing a project in the trash frees the space shown for it.</p>
    </>
  );
}
