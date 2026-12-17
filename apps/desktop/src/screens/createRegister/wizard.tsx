import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";

export function Footer({ onBack, children }: { onBack?: () => void; children: ReactNode }) {
  return (
    <div className="button-row wizard-footer">
      {onBack && (
        <button type="button" className="button button-quiet" onClick={onBack}>
          Back
        </button>
      )}
      {children}
    </div>
  );
}

export function Fact({ icon: Icon, children }: { icon: LucideIcon; children: ReactNode }) {
  return (
    <li>
      <Icon aria-hidden size={18} />
      <span>{children}</span>
    </li>
  );
}
