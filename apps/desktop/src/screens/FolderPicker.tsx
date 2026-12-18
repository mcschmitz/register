import { Folder } from "lucide-react";
import { useEngine } from "../engine/context";
import type { FolderFor } from "../engine/registerTypes";

export function FolderPicker({
  target,
  folder,
  onChange,
  disabled = false,
}: {
  target: FolderFor;
  folder: string | null;
  disabled?: boolean;
  onChange: (folder: string) => void;
}) {
  const engine = useEngine();
  return (
    <div className="folder-picker">
      {folder && (
        <span className="path folder-chosen">
          <Folder aria-hidden size={16} />
          {folder}
        </span>
      )}
      <button
        type="button"
        disabled={disabled}
        className="button"
        onClick={() => {
          void engine.chooseFolder(target).then((chosen) => {
            if (chosen) onChange(chosen);
          });
        }}
      >
        {folder ? "Choose another folder…" : "Choose folder…"}
      </button>
    </div>
  );
}
