import { CircleAlert, UserMinus } from "lucide-react";
import { useState } from "react";
import { useTasks } from "../app/tasks";
import { useAppInfo, useEngine } from "../engine/context";
import type { Member } from "../engine/memberTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { Modal, Notice, errorMessage } from "../ui/ui";

export function RemoveAccessDialog({
  register,
  member,
  onClose,
  onRemoved,
}: {
  register: RegisterInfo;
  member: Member;
  onClose: () => void;
  onRemoved: () => void;
}) {
  const engine = useEngine();
  const tasks = useTasks();
  const { trial } = useAppInfo();
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);

  return (
    <Modal
      title={`Remove ${member.name}’s access?`}
      onClose={onClose}
      busy={working}
      footer={
        <>
          <button type="button" className="button" onClick={onClose} disabled={working}>
            Cancel
          </button>
          <button
            type="button"
            className="button button-danger-solid"
            disabled={working}
            onClick={() => {
              setWorking(true);
              setError(null);
              engine.removeAccess(register.id, member.id).then(
                () => {
                  tasks.notify(`${member.name} no longer has access to ${register.name}.`);
                  onRemoved();
                },
                (caught: unknown) => {
                  setError(caught);
                  setWorking(false);
                },
              );
            }}
          >
            <UserMinus aria-hidden size={18} />
            {working ? "Removing…" : "Remove access"}
          </button>
        </>
      }
    >
      <p>
        <strong>What stops:</strong> {member.name} can no longer open {register.name}, get new
        versions or share changes. Their invite code stops working.
      </p>
      <p>
        <strong>What stays:</strong> nothing is removed from {member.name}’s computer. The projects
        they already have stay there, and the versions they shared stay in the register.
      </p>
      <p className="muted small">
        {trial
          ? "In this trial, this only takes them off the list."
          : "It can take a few minutes until the online storage turns them away. To let them back in later, invite them again."}
      </p>
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
    </Modal>
  );
}
