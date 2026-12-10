import { CircleAlert, Download, RefreshCw } from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";
import { useAppInfo, useEngine } from "../engine/context";
import type { UpdateCheck } from "../engine/types";
import { Modal, Notice, errorMessage } from "../ui/ui";
import { useTasks } from "./tasks";

const CHECK_EVERY_MS = 12 * 60 * 60 * 1000;

type Available = Extract<UpdateCheck, { state: "available" }>;

interface Updates {
  /** The last answer, or null before the first one. */
  latest: UpdateCheck | null;
  checking: boolean;
  /** Why the last check the person started failed. Checks in the background fail quietly. */
  checkError: unknown;
  checkNow: () => void;
  /** Opens the question whether to install the version found. */
  offer: () => void;
  /** The version the banner offers, until the person puts it off. */
  banner: Available | null;
  putOff: () => void;
}

const UpdatesContext = createContext<Updates | null>(null);

/** Looks for a newer version when the app starts and twice a day, and installs one only after
 * the person agrees. Does nothing in builds that do not check for updates. */
export function UpdatesProvider({ children }: { children: ReactNode }) {
  const engine = useEngine();
  const { checksForUpdates } = useAppInfo();
  const [latest, setLatest] = useState<UpdateCheck | null>(null);
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<unknown>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);

  const look = useCallback(
    () =>
      engine.checkForUpdate().then((answer) => {
        setLatest(answer);
      }),
    [engine],
  );

  useEffect(() => {
    if (!checksForUpdates) return;
    const lookQuietly = () => {
      look().catch(() => undefined);
    };
    lookQuietly();
    const timer = setInterval(lookQuietly, CHECK_EVERY_MS);
    return () => {
      clearInterval(timer);
    };
  }, [checksForUpdates, look]);

  const available = latest?.state === "available" ? latest : null;
  const value: Updates = {
    latest,
    checking,
    checkError,
    checkNow: () => {
      setChecking(true);
      setCheckError(null);
      look().then(
        () => {
          setChecking(false);
        },
        (error: unknown) => {
          setCheckError(error);
          setChecking(false);
        },
      );
    },
    offer: () => {
      setAsking(true);
    },
    banner: available && dismissed !== available.version ? available : null,
    putOff: () => {
      if (available) setDismissed(available.version);
    },
  };

  return (
    <UpdatesContext value={value}>
      {children}
      {available && asking && (
        <InstallDialog
          update={available}
          onClose={() => {
            setAsking(false);
          }}
        />
      )}
    </UpdatesContext>
  );
}

export function useUpdates(): Updates {
  const updates = useContext(UpdatesContext);
  if (!updates) throw new Error("useUpdates needs an UpdatesProvider");
  return updates;
}

export function UpdateBanner() {
  const { banner, offer, putOff } = useUpdates();
  if (!banner) return null;
  return (
    <div className="update-banner" role="status" aria-label="Newer version">
      <Download aria-hidden size={16} />
      <span>A newer version of Register ({banner.version}) is ready to install.</span>
      <button type="button" className="button button-small button-primary" onClick={offer}>
        Install…
      </button>
      <button type="button" className="button button-small button-quiet" onClick={putOff}>
        Not now
      </button>
    </div>
  );
}

function InstallDialog({ update, onClose }: { update: Available; onClose: () => void }) {
  const engine = useEngine();
  const { version } = useAppInfo();
  const tasks = useTasks();
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const busy = Object.values(tasks.running).some(Boolean);

  return (
    <Modal
      title={`Install Register ${update.version}?`}
      onClose={onClose}
      busy={installing}
      footer={
        <>
          <button type="button" className="button" onClick={onClose} disabled={installing}>
            Not now
          </button>
          <button
            type="button"
            className="button button-primary"
            disabled={installing || busy}
            onClick={() => {
              setInstalling(true);
              setError(null);
              engine.installUpdate().then(
                () => {
                  setInstalling(false);
                },
                (caught: unknown) => {
                  setError(caught);
                  setInstalling(false);
                },
              );
            }}
          >
            <RefreshCw aria-hidden size={18} />
            {installing ? "Installing…" : "Install and restart"}
          </button>
        </>
      }
    >
      <p>
        You have version {version}. Register downloads the new version, closes and opens again. Your
        registers and projects stay as they are.
      </p>
      {update.notes && (
        <>
          <h3 className="small update-notes-title">What’s new</h3>
          <p className="update-notes">{update.notes}</p>
        </>
      )}
      {busy && (
        <Notice tone="info" icon={CircleAlert}>
          Wait until Register has finished what it’s doing now.
        </Notice>
      )}
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
    </Modal>
  );
}
