import {
  ArrowDownToLine,
  FolderSearch,
  RefreshCw,
  Send,
  Undo2,
  type LucideIcon,
} from "lucide-react";
import type { ProjectSummary } from "../engine/projectTypes";
import type { Actions } from "./useRegisterActions";

interface PrimaryAction {
  label: string;
  icon: LucideIcon;
  run: () => void;
}

export function primaryAction(project: ProjectSummary, actions: Actions): PrimaryAction | null {
  switch (project.status) {
    case "not-downloaded":
    case "folder-missing":
      if (project.status === "not-downloaded" && project.existingFolder) {
        return {
          label: "Compare with the shared version",
          icon: FolderSearch,
          run: () => {
            actions.compare(project);
          },
        };
      }
      return {
        label: project.status === "folder-missing" ? "Download again" : "Download",
        icon: ArrowDownToLine,
        run: () => {
          actions.download(project);
        },
      };
    case "folder-returned":
      return {
        label: `Compare with version ${project.localVersion}`,
        icon: FolderSearch,
        run: () => {
          actions.compare(project);
        },
      };
    case "update-available":
    case "local-changes-and-update":
      return {
        label: "Get latest",
        icon: RefreshCw,
        run: () => {
          actions.open({ kind: "update", project });
        },
      };
    case "local-changes":
      return {
        label: "Share changes",
        icon: Send,
        run: () => {
          actions.open({ kind: "share", project });
        },
      };
    case "in-trash":
      return {
        label: "Put back",
        icon: Undo2,
        run: () => {
          actions.open({ kind: "put-back", project });
        },
      };
    case "up-to-date":
    case "folder-unavailable":
      return null;
  }
}
