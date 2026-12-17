import { FileUp, Users, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useEngine } from "../engine/context";
import type { RegisterId } from "../engine/registerTypes";
import type { SharedVersion } from "../engine/types";
import { bothChangingText, nextNotices, withoutProject, type ShownNotice } from "./noticeState";
import { href, navigate } from "./route";

/** What the app has to say about other members' work. The same notices reach the system's
 * notifications while the window is in the background; here they wait until dismissed. */
export function Notices() {
  const engine = useEngine();
  const [shown, setShown] = useState<ShownNotice[]>([]);
  const nextId = useRef(1);

  useEffect(
    () =>
      engine.subscribe((event) => {
        if (event.type === "show") {
          const { register, project } = event.target;
          navigate(
            register === null
              ? { screen: "registers" }
              : { screen: "register", registerId: register, projectId: project ?? undefined },
          );
        }
        const id = nextId.current++;
        setShown((all) => nextNotices(all, event, id));
      }),
    [engine],
  );

  if (shown.length === 0) return null;
  const dismiss = (id: number) => {
    setShown((all) => all.filter((n) => n.id !== id));
  };
  /** Following a notice's link is reading it: what it said about that project goes. */
  const followed = (id: number, project: string) => {
    setShown((all) => withoutProject(all, id, project));
  };
  return (
    <div className="notices" role="status" aria-live="polite" aria-label="Notices">
      {shown.map(({ id, register, notice }) => (
        <div key={id} className={`notice-card notice-card-${notice.kind}`}>
          {notice.kind === "both-changing" ? (
            <Users aria-hidden size={18} />
          ) : (
            <FileUp aria-hidden size={18} />
          )}
          <div className="notice-card-text">
            {notice.kind === "both-changing" ? (
              <BothChanging
                register={register}
                {...notice}
                onFollow={() => {
                  dismiss(id);
                }}
              />
            ) : (
              <NewVersions
                register={register}
                versions={notice.versions}
                onFollow={(project) => {
                  followed(id, project);
                }}
              />
            )}
          </div>
          <button
            type="button"
            className="icon-button"
            aria-label="Dismiss"
            onClick={() => {
              dismiss(id);
            }}
          >
            <X aria-hidden size={16} />
          </button>
        </div>
      ))}
    </div>
  );
}

function projectHref(register: RegisterId, project: string) {
  return href({ screen: "register", registerId: register, projectId: project });
}

function BothChanging({
  register,
  project,
  name,
  others,
  onFollow,
}: {
  register: RegisterId;
  project: string;
  name: string;
  others: Parameters<typeof bothChangingText>[1];
  onFollow: () => void;
}) {
  const text = bothChangingText(name, others);
  return (
    <>
      <p className="notice-card-title">{text.title}</p>
      <p>{text.body}</p>
      <a href={projectHref(register, project)} onClick={onFollow}>
        Show {name}
      </a>
    </>
  );
}

function shared(version: SharedVersion) {
  const note = version.message.trim();
  return note ? `${version.author.name}: ${note}` : version.author.name;
}

function NewVersions({
  register,
  versions,
  onFollow,
}: {
  register: RegisterId;
  versions: SharedVersion[];
  onFollow: (project: string) => void;
}) {
  const [only] = versions;
  if (versions.length === 1 && only) {
    const note = only.message.trim();
    return (
      <>
        <p className="notice-card-title">New version of {only.name}</p>
        <p>
          {only.author.name} shared version {only.number}
          {note ? `: ${note}` : "."}
        </p>
        <a
          href={projectHref(register, only.project)}
          onClick={() => {
            onFollow(only.project);
          }}
        >
          Show {only.name}
        </a>
      </>
    );
  }
  return (
    <>
      <p className="notice-card-title">New versions</p>
      <ul className="notice-card-list">
        {versions.map((version) => (
          <li key={version.project}>
            <a
              href={projectHref(register, version.project)}
              onClick={() => {
                onFollow(version.project);
              }}
            >
              {version.name}
            </a>{" "}
            · {shared(version)}
          </li>
        ))}
      </ul>
    </>
  );
}
