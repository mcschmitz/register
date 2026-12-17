import {
  type Activity,
  EngineError,
  type AbsentAnswer,
  type AbsentFiles,
  type AddingProject,
  type Applied,
  type AppInfo,
  type BackupInfo,
  type ChangeCounts,
  type ChangePreview,
  type Conflict,
  type ConflictChoice,
  type CreateRegisterInput,
  type Engine,
  type EngineEvent,
  type ErasePreview,
  type FileChange,
  type FileProblem,
  type FolderComparison,
  type IdentityChoice,
  type InviteDetails,
  type InviteMade,
  type LeftOver,
  type LiveSetInfo,
  type Member,
  type NewFolder,
  type NotificationSettings,
  type OnProgress,
  type Progress,
  type OwnedDetails,
  type OwnerAccessMode,
  type OwnerDevice,
  type OwnerDevices,
  type Ended,
  type OwnerAccessReplaced,
  type ProjectDetail,
  type ProjectList,
  type ProjectStatus,
  type ProjectSummary,
  type RegisterEntry,
  type RegisterInfo,
  type Restored,
  type SharedVersion,
  type SetupDetails,
  type SharePreview,
  type StagedContent,
  type Storage,
  type StorageProvider,
  type StorageSetup,
  type StorageUsage,
  type TrashRetention,
  type UnreadableProject,
  type UpdateCheck,
  type VersionInfo,
  type Warning,
} from "./types";

// In-memory stand-in for the engine. It keeps real file lists per version and per local
// folder, so statuses, previews and conflicts follow the rules in docs/architecture.md.

export class MockEngine implements Engine {

  private notifications: NotificationSettings = { enabled: true, blocked: false };

  appInfo(): Promise<AppInfo> {
    return this.settle({
      trial: this.trial,
      version: "0.1.0",
      checksForUpdates: true,
      savesPrivateFiles: true,
      computerName: COMPUTER_NAME,
    });
  }

  checkForUpdate(): Promise<UpdateCheck> {
    return this.settle(
      this.newerVersion
        ? {
            state: "available",
            version: this.newerVersion,
            notes: "Faster downloads of large projects.",
          }
        : { state: "up-to-date" },
    );
  }

  /** The real app restarts into the new version; the mock only takes the time. */
  async installUpdate(): Promise<undefined> {
    await this.wait(1500);
    return undefined;
  }

  notificationSettings(): Promise<NotificationSettings> {
    return this.settle(this.notifications);
  }

  setNotifications(enabled: boolean): Promise<NotificationSettings> {
    this.notifications = { ...this.notifications, enabled };
    return this.settle(this.notifications);
  }

  subscribe(listener: (event: EngineEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Sends what a register's background monitor would, for tests. */
  report(event: EngineEvent) {
    this.emit(event);
  }

}
