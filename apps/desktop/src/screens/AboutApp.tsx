import { CircleAlert, Info } from "lucide-react";
import { useUpdates } from "../app/updates";
import { useAppInfo } from "../engine/context";
import { Notice, errorMessage } from "../ui/ui";

export function AboutApp() {
  const { version, checksForUpdates } = useAppInfo();
  return (
    <section className="settings-section">
      <h2>
        <Info aria-hidden size={18} /> About Register
      </h2>
      <p>This is Register {version}.</p>
      {checksForUpdates ? (
        <UpdateStatus />
      ) : (
        <p className="muted">
          This copy of Register doesn’t look for newer versions. Ask whoever gave it to you for the
          latest one.
        </p>
      )}
    </section>
  );
}

function UpdateStatus() {
  const { latest, checking, checkError, checkNow, offer } = useUpdates();
  return (
    <>
      <p className="muted">
        Register looks for a newer version when it starts and asks you before installing it.
      </p>
      {latest?.state === "up-to-date" && !checking && <p>You have the latest version.</p>}
      {latest?.state === "available" && <p>Version {latest.version} is ready to install.</p>}
      {checkError !== null && !checking && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(checkError)}
        </Notice>
      )}
      <div className="button-row">
        {latest?.state === "available" ? (
          <button type="button" className="button button-primary" onClick={offer}>
            Install…
          </button>
        ) : (
          <button type="button" className="button" disabled={checking} onClick={checkNow}>
            {checking ? "Looking…" : "Look for a newer version"}
          </button>
        )}
      </div>
    </>
  );
}
