import { navigate } from "../app/route";
import { useTasks } from "../app/tasks";
import type { ProjectSummary } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import type { Actions, DialogRequest } from "./useRegisterActions";
import { AddProjectDialog } from "../dialogs/AddProjectDialog";
import { CompareDialog } from "../dialogs/CompareDialog";
import { UseFolderDialog } from "../dialogs/UseFolderDialog";
import {
  ConfirmCancelAdd,
  ConfirmFreeUpSpace,
  ConfirmMoveToTrash,
  ConfirmPutBack,
} from "../dialogs/ConfirmDialogs";
import { EraseDialog } from "../dialogs/EraseDialog";
import { InviteDialog } from "../dialogs/InviteDialog";
import { RestoreDialog } from "../dialogs/RestoreDialog";
import { ShareDialog } from "../dialogs/ShareDialog";
import { UpdateDialog } from "../dialogs/UpdateDialog";

export function RegisterDialog({
  register,
  dialog,
  actions,
  projects,
  close,
  onInvited,
}: {
  register: RegisterInfo;
  dialog: DialogRequest | null;
  actions: Actions;
  projects: ProjectSummary[];
  close: () => void;
  onInvited: () => void;
}) {
  const tasks = useTasks();
  // Finished comparisons wait with the tasks until the current dialog closes.
  if (!dialog) {
    const held = tasks.comparisons[register.id]?.[0];
    if (!held) return null;
    return (
      <CompareDialog
        key={`${held.project.id}:${String(held.comparison.targetVersion)}`}
        register={register}
        project={held.project}
        comparison={held.comparison}
        onClose={() => {
          tasks.dropComparison(register.id);
        }}
      />
    );
  }
  switch (dialog.kind) {
    case "use-folder":
      return (
        <UseFolderDialog
          register={register}
          project={dialog.project}
          onClose={close}
          onUse={(folder) => {
            close();
            actions.compare(dialog.project, folder);
          }}
        />
      );
    case "add":
      return (
        <AddProjectDialog
          register={register}
          onClose={close}
          onUseFor={(projectId, folder) => {
            const project = projects.find((p) => p.id === projectId);
            close();
            if (!project) return;
            navigate({ screen: "register", registerId: register.id, projectId });
            actions.compare(project, folder);
          }}
          onStarted={(started) => {
            for (const adding of started) actions.continueAdd(adding);
            const first = started[0];
            if (first) {
              navigate({ screen: "register", registerId: register.id, projectId: first.id });
            }
          }}
        />
      );
    case "cancel-add":
      return (
        <ConfirmCancelAdd
          adding={dialog.adding}
          onClose={close}
          onConfirm={() => {
            actions.cancelAdd(dialog.adding);
          }}
        />
      );
    case "share":
      return <ShareDialog register={register} project={dialog.project} onClose={close} />;
    case "update":
      return <UpdateDialog register={register} project={dialog.project} onClose={close} />;
    case "restore":
      return (
        <RestoreDialog
          register={register}
          project={dialog.project}
          version={dialog.version}
          onClose={close}
        />
      );
    case "free":
      return (
        <ConfirmFreeUpSpace
          register={register}
          project={dialog.project}
          onClose={close}
          onShareFirst={() => {
            actions.open({ kind: "share", project: dialog.project });
          }}
        />
      );
    case "trash":
      return <ConfirmMoveToTrash register={register} project={dialog.project} onClose={close} />;
    case "erase":
      return <EraseDialog register={register} project={dialog.project} onClose={close} />;
    case "invite":
      return <InviteDialog register={register} onClose={close} onInvited={onInvited} />;
    case "put-back":
      return <ConfirmPutBack register={register} project={dialog.project} onClose={close} />;
  }
}
