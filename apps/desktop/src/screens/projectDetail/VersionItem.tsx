import { FileWarning, Undo2 } from "lucide-react";
import type { UnreadableVersion, VersionInfo } from "../../engine/projectTypes";
import type { RegisterInfo } from "../../engine/registerTypes";
import { describeCounts, formatFull, formatSize, formatWhen } from "../../format";
import { Avatar } from "../../ui/ui";

export function UnreadableItem({ version }: { version: UnreadableVersion }) {
  return (
    <li className="version is-unreadable">
      <span className="avatar avatar-blank" aria-hidden>
        <FileWarning size={14} />
      </span>
      <div className="version-body">
        <div className="version-head">
          <span className="version-number">Version {version.number}</span>
          <span className="muted">
            <time dateTime={version.publishedAt} title={formatFull(version.publishedAt)}>
              {formatWhen(version.publishedAt)}
            </time>
          </span>
        </div>
        <p className="version-message muted">
          Can’t be read here: {version.reason}. The other versions aren’t affected.
        </p>
      </div>
    </li>
  );
}

export function VersionItem({
  register,
  version,
  isLatest,
  isLocal,
  canRestore,
  onRestore,
}: {
  register: RegisterInfo;
  version: VersionInfo;
  isLatest: boolean;
  isLocal: boolean;
  canRestore: boolean;
  onRestore: () => void;
}) {
  const mine = version.author.id === register.me.id;
  const shownAt = version.publishedAt ?? version.createdAt;
  return (
    <li className={isLocal ? "version is-local" : "version"}>
      <Avatar member={version.author} />
      <div className="version-body">
        <div className="version-head">
          <span className="version-number">Version {version.number}</span>
          <span className="muted">
            {mine ? "You" : version.author.name} ·{" "}
            <time dateTime={shownAt} title={formatFull(shownAt)}>
              {formatWhen(shownAt)}
            </time>
          </span>
          {isLocal && <span className="tag tag-local">On this computer</span>}
          {version.restoredFrom !== null && !version.deleted && (
            <span className="tag">
              <Undo2 aria-hidden size={12} /> From version {version.restoredFrom}
            </span>
          )}
        </div>
        <p className="version-message">{version.message}</p>
        {!version.deleted && (
          <p className="muted small">
            {describeCounts(version.changes)} · {formatSize(version.sizeBytes)}
          </p>
        )}
      </div>
      {canRestore && !isLatest && (
        <button
          type="button"
          className="button button-quiet button-small"
          onClick={onRestore}
          aria-label={`Restore version ${version.number}`}
        >
          Restore
        </button>
      )}
    </li>
  );
}
