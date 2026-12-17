import type { AppInfo, Engine, EngineEvent, NotificationSettings, UpdateCheck } from "../types";
import { MockMembers } from "./members";
import { COMPUTER_NAME } from "./sampleData";

// In-memory stand-in for the engine. It keeps real file lists per version and per local
// folder, so statuses, previews and conflicts follow the rules in docs/architecture.md.

export class MockEngine extends MockMembers implements Engine {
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
