import {
  ChevronRight,
  FolderKey,
  FolderPlus,
  FolderSearch,
  KeyRound,
  Library,
  Unlink,
} from "lucide-react";
import { useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, navigate } from "../app/route";
import { isAccessNotActive, useAppInfo, useEngine, useLive } from "../engine/context";
import type { RegisterEntry, RegisterInfo } from "../engine/registerTypes";
import { plural, summarizeStorage } from "../format";
import { StorageText, errorMessage } from "../ui/ui";
import { isMemberAccessRefused } from "./JoinAgain";
import { isOwnerAccessRefused } from "./ReplaceOwnerAccess";

export function RegisterList({ entries }: { entries: RegisterEntry[] }) {
  if (entries.length === 0) return <Welcome />;
  return (
    <>
      <TopBar title={<h1 className="topbar-title">Your registers</h1>} />
      <main className="page narrow">
        <ul className="register-list">
          {entries.map((entry) =>
            entry.state === "open" ? (
              <RegisterCard key={entry.register.id} register={entry.register} />
            ) : (
              <UnavailableCard key={entry.folder} entry={entry} />
            ),
          )}
        </ul>
        <div className="button-row">
          <a className="button" href={href({ screen: "join" })}>
            <KeyRound aria-hidden size={18} />
            Join with an invite code
          </a>
          <a className="button" href={href({ screen: "create" })}>
            <FolderPlus aria-hidden size={18} />
            Create a register
          </a>
          <a className="button" href={href({ screen: "open-own" })}>
            <FolderKey aria-hidden size={18} />
            Open a register you own
          </a>
        </div>
      </main>
    </>
  );
}

function RegisterCard({ register }: { register: RegisterInfo }) {
  const { trial } = useAppInfo();
  const projects = useLive(
    (e) => e.listProjects(register.id),
    `projects:${register.id}`,
    register.id,
  );
  const live =
    projects.state === "ready" ? projects.data.projects.filter((p) => p.status !== "in-trash") : [];
  const needsAttention = live.filter(
    (p) => p.status !== "up-to-date" && p.status !== "not-downloaded",
  ).length;
  return (
    <li className="card register-card">
      <span className="register-icon" aria-hidden>
        <Library size={22} />
      </span>
      <div className="register-text">
        <a
          className="stretched-link register-name"
          href={href({ screen: "register", registerId: register.id })}
        >
          {register.name}
        </a>
        <span className="muted">
          {projects.state === "ready" ? (
            <>
              {plural(live.length, "project")}
              {needsAttention > 0 && (
                <>
                  {" · "}
                  <span className="attention">{needsAttention} need a look</span>
                </>
              )}
            </>
          ) : projects.state === "error" ? (
            isOwnerAccessRefused(register, projects.error) ? (
              <span className="attention">The online storage refused your owner access</span>
            ) : isMemberAccessRefused(register, projects.error) ? (
              <span className="attention">The online storage refused your access</span>
            ) : isAccessNotActive(projects.error) ? (
              "Your access isn’t active yet. Register keeps trying."
            ) : (
              "Can’t reach the online storage right now"
            )
          ) : (
            "Looking for changes…"
          )}
        </span>
        <span className="muted small storage-line">
          <StorageText words={summarizeStorage(register.storage, trial)} />
        </span>
        <span className="muted small path">{register.folder}</span>
      </div>
      <ChevronRight aria-hidden size={20} className="muted" />
    </li>
  );
}

function UnavailableCard({ entry }: { entry: Extract<RegisterEntry, { state: "unavailable" }> }) {
  const engine = useEngine();
  const [error, setError] = useState<unknown>(null);
  const name = entry.folder.split(/[\\/]/).filter(Boolean).at(-1) ?? entry.folder;

  const locate = async () => {
    setError(null);
    try {
      const folder = await engine.chooseFolder("locate");
      if (!folder) return;
      const register = await engine.locateRegister(entry.folder, folder);
      navigate({ screen: "register", registerId: register.id });
    } catch (caught) {
      setError(caught);
    }
  };

  return (
    <li className="card register-card is-unavailable">
      <span className="register-icon" aria-hidden>
        <Unlink size={22} />
      </span>
      <div className="register-text">
        <span className="register-name">{name}</span>
        <span className="muted">
          {entry.reason === "folder-missing"
            ? "Register can’t find this folder. It may have been moved, renamed, or be on a drive that isn’t connected."
            : entry.message}
        </span>
        <span className="muted small path">{entry.folder}</span>
        {error !== null && (
          <span className="small problem-text" role="alert">
            {errorMessage(error)}
          </span>
        )}
        <div className="button-row compact">
          {entry.reason === "folder-missing" && (
            <button type="button" className="button button-small" onClick={() => void locate()}>
              <FolderSearch aria-hidden size={16} />
              Find it…
            </button>
          )}
          {entry.reason === "owner-access-lost" && (
            <a
              className="button button-small"
              href={href({ screen: "owner-access", folder: entry.folder })}
            >
              <KeyRound aria-hidden size={16} />
              Replace owner access…
            </a>
          )}
          {entry.reason === "no-access" && (
            <a
              className="button button-small"
              href={href({ screen: "join-again", folder: entry.folder })}
            >
              <KeyRound aria-hidden size={16} />
              Join again with a new invite code…
            </a>
          )}
          <button
            type="button"
            className="button button-small button-quiet"
            onClick={() => {
              engine.forgetRegister(entry.folder).catch(setError);
            }}
          >
            Remove from this list
          </button>
        </div>
      </div>
    </li>
  );
}

function Welcome() {
  const { trial } = useAppInfo();
  return (
    <>
      <TopBar />
      <main className="page narrow welcome">
        <img className="welcome-mark" src="/icon.svg" alt="" width={72} height={72} />
        <h1>Share projects with the people you work with</h1>
        <p className="lead">
          Register keeps every version of your projects and shares them with the people you choose.
          You can always go back to an earlier version.
        </p>
        <div className="choice-grid">
          <a className="choice" href={href({ screen: "join" })}>
            <KeyRound aria-hidden size={24} />
            <strong>Join with an invite code</strong>
            <span className="muted">Someone sent you a code to join their register.</span>
          </a>
          <a className="choice" href={href({ screen: "create" })}>
            <FolderPlus aria-hidden size={24} />
            <strong>Create a register</strong>
            <span className="muted">
              Start your own and invite others.{" "}
              {trial
                ? "In this trial a folder on this computer stands in for online storage."
                : "You’ll need an online storage account."}
            </span>
          </a>
          <a className="choice" href={href({ screen: "open-own" })}>
            <FolderKey aria-hidden size={24} />
            <strong>Open a register you own</strong>
            <span className="muted">
              You set up a register on another computer, or lost the one that had it.
            </span>
          </a>
        </div>
      </main>
    </>
  );
}
