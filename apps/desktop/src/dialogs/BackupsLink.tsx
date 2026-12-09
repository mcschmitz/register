import { useEngine } from "../engine/context";

export function BackupsLink({ registerId }: { registerId: string }) {
  const engine = useEngine();
  return (
    <button
      type="button"
      className="link-button"
      onClick={() => {
        void engine.showBackups(registerId);
      }}
    >
      Open the backup folder
    </button>
  );
}
