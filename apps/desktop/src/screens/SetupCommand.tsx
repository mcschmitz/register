import { Check, Copy } from "lucide-react";
import { useState } from "react";

export function SetupCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="setup-command">
      <code>{command}</code>
      <button
        type="button"
        className="button button-small"
        onClick={() => {
          void navigator.clipboard.writeText(command).then(() => {
            setCopied(true);
          });
        }}
      >
        {copied ? <Check aria-hidden size={16} /> : <Copy aria-hidden size={16} />}
        {copied ? "Copied" : "Copy command"}
      </button>
    </div>
  );
}
