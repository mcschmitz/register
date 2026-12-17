import { CircleAlert, UserMinus } from "lucide-react";
import { useState } from "react";
import { useLive } from "../engine/context";
import type { Member } from "../engine/memberTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { RemoveAccessDialog } from "../dialogs/RemoveAccessDialog";
import { Avatar, Notice, Skeleton, errorMessage } from "../ui/ui";
import { OwnerAccessRefused, isOwnerAccessRefused } from "./ReplaceOwnerAccess";

export function People({ register, reload }: { register: RegisterInfo; reload: number }) {
  const [removing, setRemoving] = useState<Member | null>(null);
  const [removed, setRemoved] = useState(0);
  const members = useLive(
    (e) => e.listMembers(register.id),
    `members:${register.id}:${reload}:${removed}`,
  );

  return (
    <main className="page narrow" aria-label="People">
      <p className="lead">
        Everyone here can open {register.name}, get its projects and share new versions. Each person
        has their own invite code. Whoever holds a code can join as that person until you remove
        them. A passphrase keeps a code from working on its own.
      </p>
      <ul className="people-list">
        <li className="person">
          <Avatar member={register.me} size={34} />
          <span className="person-name">
            {register.me.name} <span className="muted">(you)</span>
          </span>
          <span className="tag">Owner</span>
        </li>
        {members.state === "ready" &&
          members.data.map((member) => (
            <li key={member.id} className="person">
              <Avatar member={member} size={34} />
              <span className="person-name">{member.name}</span>
              <button
                type="button"
                className="button button-quiet button-small button-danger"
                aria-label={`Remove access: ${member.name}`}
                onClick={() => {
                  setRemoving(member);
                }}
              >
                <UserMinus aria-hidden size={16} />
                Remove access
              </button>
            </li>
          ))}
      </ul>
      {members.state === "loading" && <Skeleton lines={2} />}
      {members.state === "ready" && members.data.length === 0 && (
        <p className="empty-note muted">
          Nobody else yet. Choose “Invite someone” to share projects with another person.
        </p>
      )}
      {members.state === "error" && isOwnerAccessRefused(register, members.error) && (
        <OwnerAccessRefused register={register} />
      )}
      {members.state === "error" && !isOwnerAccessRefused(register, members.error) && (
        <Notice tone="problem" icon={CircleAlert}>
          <p>{errorMessage(members.error)}</p>
          <button
            type="button"
            className="link-button"
            onClick={() => {
              setRemoved((n) => n + 1);
            }}
          >
            Try again
          </button>
        </Notice>
      )}
      {removing && (
        <RemoveAccessDialog
          register={register}
          member={removing}
          onClose={() => {
            setRemoving(null);
          }}
          onRemoved={() => {
            setRemoving(null);
            setRemoved((n) => n + 1);
          }}
        />
      )}
    </main>
  );
}

export function NotOwner() {
  return (
    <main className="page narrow" aria-label="People">
      <p className="lead">Only the register’s owner can see and change who has access.</p>
    </main>
  );
}
