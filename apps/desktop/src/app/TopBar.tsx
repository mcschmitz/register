import { ChevronLeft } from "lucide-react";
import type { ReactNode } from "react";
import { ThemeSwitch } from "./theme";

export function TopBar({
  back,
  title,
  actions,
  className,
}: {
  className?: string;
  back?: { href: string; label: string };
  title?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <header className={className ? `topbar ${className}` : "topbar"}>
      <div className="topbar-start">
        {back && (
          <a className="back-link" href={back.href}>
            <ChevronLeft aria-hidden size={18} />
            {back.label}
          </a>
        )}
        {title}
      </div>
      <div className="topbar-end">
        {actions}
        <ThemeSwitch />
      </div>
    </header>
  );
}
