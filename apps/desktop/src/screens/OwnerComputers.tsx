import { CircleAlert, Laptop, LogOut, Power } from "lucide-react";
import { useState } from "react";
import { navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import { useEngine, useLive } from "../engine/context";
import type { OwnerDevice, OwnerDevices } from "../engine/memberTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { EngineError } from "../engine/types";
import { formatDay, providerName } from "../format";
import { Modal, Notice, Skeleton, errorMessage } from "../ui/ui";

/** The computers with owner access to `register`, where its storage can list them. */
export function OwnerComputers({ register }: { register: RegisterInfo }) {
  const [changed, setChanged] = useState(0);
  const [ending, setEnding] = useState<OwnerDevice | null>(null);
  const listed = useLive(
    (e) => e.ownerDevices(register.id),
    `owner-devices:${register.id}:${changed}`,
    register.id,
  );

  if (listed.state === "loading") return <Skeleton lines={2} />;
  if (listed.state === "error") {
    const kind = listed.error instanceof EngineError ? listed.error.kind : null;
    if (kind === "owner-devices-unsupported") {
      return (
        <p className="muted">
          {providerName(register.storage.provider)} can’t show your computers as owner yet.
        </p>
      );
    }
    return (
      <Notice tone={kind === "needs-storage-update" ? "info" : "problem"} icon={CircleAlert}>
        <p>{errorMessage(listed.error)}</p>
        <button
          type="button"
          className="link-button"
          onClick={() => {
            setChanged((n) => n + 1);
          }}
        >
          Try again
        </button>
      </Notice>
    );
  }

  const { devices } = listed.data;
  return (
    <>
      <p>
        Each of these computers can open {register.name} as its owner. To add a computer, choose
        Open a register you own on it. To end owner access on all of them at once, use Replace owner
        access below.
      </p>
      <ul className="people-list">
        {devices.map((device) => (
          <li key={device.id} className="person">
            <Laptop aria-hidden size={22} />
            <span className="person-name">
              {device.name ?? "A computer without a name"}
              {device.added && (
                <span className="muted small"> · added {formatDay(device.added)}</span>
              )}
            </span>
            {device.thisComputer && <span className="tag">This computer</span>}
            <button
              type="button"
              className="button button-quiet button-small button-danger"
              aria-label={
                device.thisComputer
                  ? "Stop using this computer as owner"
                  : `End owner access: ${otherComputer(device)}`
              }
              onClick={() => {
                setEnding(device);
              }}
            >
              {device.thisComputer ? (
                <LogOut aria-hidden size={16} />
              ) : (
                <Power aria-hidden size={16} />
              )}
              {device.thisComputer ? "Stop using this computer" : "End…"}
            </button>
          </li>
        ))}
      </ul>
      {ending && (
        <EndComputerDialog
          register={register}
          device={ending}
          listed={listed.data}
          onClose={() => {
            setEnding(null);
          }}
          onEnded={() => {
            setEnding(null);
            setChanged((n) => n + 1);
          }}
        />
      )}
    </>
  );
}

function EndComputerDialog({
  register,
  device,
  listed,
  onClose,
  onEnded,
}: {
  register: RegisterInfo;
  device: OwnerDevice;
  listed: OwnerDevices;
  onClose: () => void;
  onEnded: () => void;
}) {
  const engine = useEngine();
  const tasks = useTasks();
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const other = otherComputer(device);
  const Other = other.charAt(0).toUpperCase() + other.slice(1);
  const soon =
    listed.endingTakesEffect === "within-a-minute" ? "within a minute" : "within an hour";
  const onlyOne = listed.devices.length === 1;

  const end = () => {
    setWorking(true);
    setError(null);
    engine.endOwnerDevice(register.id, device.id).then(
      (ended) => {
        if (ended === "this-computer") {
          tasks.notify(`This computer no longer opens ${register.name} as its owner.`);
          navigate({ screen: "registers" });
          return;
        }
        tasks.notify(`${Other} no longer has owner access to ${register.name}.`);
        onEnded();
      },
      (caught: unknown) => {
        setError(caught);
        setWorking(false);
      },
    );
  };

  return (
    <Modal
      title={
        device.thisComputer
          ? "Stop using this computer as owner?"
          : `End the owner access of ${other}?`
      }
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
            onClick={end}
          >
            {working
              ? "Ending…"
              : device.thisComputer
                ? "Stop using it as owner"
                : "End owner access"}
          </button>
        </>
      }
    >
      {device.thisComputer ? (
        <>
          <p>
            <strong>What stops:</strong> this computer no longer opens {register.name} as its owner.
            It stays in your list of registers without owner access, and you can remove it from the
            list there. Your projects stay in its folder.
          </p>
          {onlyOne ? (
            <p>
              <strong>It is your only computer as owner.</strong> Afterwards no computer can invite
              or remove people, or end owner access, until you add one in the storage provider’s
              terminal.
            </p>
          ) : (
            <p>
              <strong>What stays:</strong> your other computers keep their owner access.
            </p>
          )}
          <p className="muted small">
            To use this computer as owner again, choose Replace owner access next to the register
            and keep your other computers’ owner access.
          </p>
        </>
      ) : (
        <>
          <p>
            <strong>What stops:</strong> {Other} can no longer open {register.name} as its owner. It
            stops reaching the online storage {soon}. The register folder on it stays as it is.
          </p>
          <p>
            <strong>Lost or stolen?</strong> Then replace owner access on all your computers
            instead: its access may already have been copied, and only replacing all of it ends
            every copy.
          </p>
        </>
      )}
      {error !== null && (
        <Notice tone="problem" icon={CircleAlert}>
          {errorMessage(error)}
        </Notice>
      )}
    </Modal>
  );
}

/** Another computer as the owner can tell it apart: by its name, or else by when it was added. */
function otherComputer(device: OwnerDevice): string {
  if (device.name) return device.name;
  return device.added
    ? `the computer without a name added ${formatDay(device.added)}`
    : "a computer without a name";
}
