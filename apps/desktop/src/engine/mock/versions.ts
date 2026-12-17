import type {
  Applied,
  BackupInfo,
  ChangePreview,
  ConflictChoice,
  ErasePreview,
  LeftOver,
  OnProgress,
  Restored,
  SharePreview,
  StorageUsage,
  VersionInfo,
} from "../projectTypes";
import { EngineError } from "../types";
import { type VersionRecord, file, minutesAgo, now, version } from "./model";
import { MockProjects } from "./projects";
import {
  diff,
  latestVersion,
  liveSets,
  problems,
  requireLocal,
  restorePreview,
  storedBytes,
  sum,
  updatePlan,
  versionFiles,
  versionInfo,
} from "./rules";

export class MockVersions extends MockProjects {
  previewShare(registerId: string, projectId: string): Promise<SharePreview> {
    const p = this.project(registerId, projectId);
    const local = requireLocal(p);
    const changes = diff(versionFiles(p, local.base), local.files);
    return this.settle({
      nextVersion: latestVersion(p).number + 1,
      changes,
      uploadBytes: sum(changes.filter((c) => c.kind !== "removed")),
      problems: problems(local.files),
      warnings: p.warnings ?? [],
      liveSets: liveSets(local.files),
    });
  }

  async share(
    registerId: string,
    projectId: string,
    message: string,
    onProgress: OnProgress,
  ): Promise<VersionInfo> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const local = requireLocal(p);
    if (local.base !== latestVersion(p).number) {
      throw new EngineError(
        "newer-version-exists",
        "Someone shared a newer version first. Get it, then try again.",
      );
    }
    if (problems(local.files).length > 0) {
      throw new EngineError("blocked-by-files", "Some files need your attention first.");
    }
    const changes = diff(versionFiles(p, local.base), local.files);
    await this.transfer("uploading", changes, onProgress);
    if (p.loseNextShareTo) {
      const winner = p.loseNextShareTo;
      p.loseNextShareTo = undefined;
      const files = new Map(latestVersion(p).files);
      files.set("Footage/Ferry deck.mov", file(184_000_000, "race"));
      p.versions.push(
        version(p.versions.length + 1, winner, minutesAgo(1), "Shots from the ferry deck", files),
      );
      this.changed(registerId);
      throw new EngineError(
        "newer-version-exists",
        "Someone shared a newer version first. Get it, then try again.",
      );
    }
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      deleted: false,
      files: new Map(local.files),
    };
    p.versions.push(record);
    local.base = record.number;
    this.changed(registerId);
    return versionInfo(p, record);
  }

  previewUpdate(
    registerId: string,
    projectId: string,
    choices: Record<string, ConflictChoice>,
  ): Promise<ChangePreview> {
    const p = this.project(registerId, projectId);
    return this.settle(
      updatePlan(p, latestVersion(p).number, choices, this.register(registerId).info.me).preview,
    );
  }

  async update(
    registerId: string,
    projectId: string,
    targetVersion: number,
    choices: Record<string, ConflictChoice>,
    onProgress: OnProgress,
  ): Promise<Applied> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const plan = updatePlan(p, targetVersion, choices, register.info.me);
    await this.transfer(
      "downloading",
      plan.preview.changes.filter((c) => c.kind !== "removed"),
      onProgress,
    );
    p.local = { base: targetVersion, files: plan.result };
    const backup = this.backup(register, p, plan.preview.backedUp);
    this.changed(registerId);
    return { version: targetVersion, backup };
  }

  previewRestore(registerId: string, projectId: string, number: number): Promise<ChangePreview> {
    const p = this.project(registerId, projectId);
    return this.settle(restorePreview(p, number));
  }

  async restore(
    registerId: string,
    projectId: string,
    number: number,
    message: string,
    onProgress: OnProgress,
  ): Promise<Restored> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const preview = restorePreview(p, number);
    await this.transfer(
      "downloading",
      preview.changes.filter((c) => c.kind !== "removed"),
      onProgress,
    );
    const backup = this.backup(register, p, preview.backedUp);
    const files = new Map(versionFiles(p, number));
    if (!preview.publishes) {
      const latest = latestVersion(p);
      p.local = { base: latest.number, files };
      this.changed(registerId);
      return { version: versionInfo(p, latest), published: false, backup };
    }
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      restoredFrom: number,
      deleted: false,
      files,
    };
    p.versions.push(record);
    p.local = { base: record.number, files: new Map(files) };
    this.changed(registerId);
    return { version: versionInfo(p, record), published: true, backup };
  }

  async freeUpSpace(
    registerId: string,
    projectId: string,
    discardUnshared: boolean,
  ): Promise<BackupInfo | null> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const local = requireLocal(p);
    const unshared = diff(versionFiles(p, local.base), local.files).filter(
      (c) => c.kind !== "removed",
    );
    if (unshared.length > 0 && !discardUnshared) {
      throw new EngineError(
        "unshared-changes",
        "This project has changes nobody else has yet. Share them first, or choose to set them aside.",
      );
    }
    const backup = this.backup(
      register,
      p,
      unshared.map((c) => c.path),
    );
    p.local = null;
    this.changed(registerId);
    return backup;
  }

  async moveToTrash(registerId: string, projectId: string, message: string): Promise<VersionInfo> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      deleted: true,
      trashDays: register.trashDays,
      files: new Map(),
    };
    p.versions.push(record);
    this.changed(registerId);
    return versionInfo(p, record);
  }

  async putBack(registerId: string, projectId: string, message: string): Promise<VersionInfo> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const lastKept = [...p.versions].reverse().find((v) => !v.deleted);
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.info.me,
      createdAt: now(),
      message,
      restoredFrom: lastKept?.number,
      deleted: false,
      files: new Map(lastKept?.files),
    };
    p.versions.push(record);
    if (p.local && diff(p.local.files, record.files).length === 0) p.local.base = record.number;
    this.changed(registerId);
    return versionInfo(p, record);
  }

  listLeftOver(registerId: string): Promise<LeftOver> {
    const register = this.register(registerId);
    return this.settle({
      backupsFolder: `${register.info.folder}/.register/backups`,
      backups: register.backups,
      staged: register.staged,
    });
  }

  async removeBackup(registerId: string, id: string): Promise<void> {
    await this.wait(200);
    const register = this.register(registerId);
    register.backups = register.backups.filter((b) => b.id !== id);
    this.changed(registerId);
  }

  async removeStaged(registerId: string, projectId: string): Promise<void> {
    await this.wait(200);
    const register = this.register(registerId);
    register.staged = register.staged.filter((s) => s.project !== projectId);
    this.changed(registerId);
  }

  storageUsage(registerId: string): Promise<StorageUsage> {
    const register = this.register(registerId);
    const projects = register.projects
      .map((p) => ({
        id: p.id,
        name: p.name,
        inTrash: latestVersion(p).deleted,
        versions: p.versions.length,
        sizeBytes: storedBytes(p),
      }))
      .sort((a, b) => a.name.localeCompare(b.name));
    return this.settle({
      projects,
      totalBytes: projects.reduce((total, p) => total + p.sizeBytes, 0),
    });
  }

  previewErase(registerId: string, projectId: string): Promise<ErasePreview> {
    const p = this.project(registerId, projectId);
    if (!latestVersion(p).deleted) {
      return Promise.reject(
        new EngineError("not-in-trash", "Someone already put this project back."),
      );
    }
    return this.settle({
      project: p.id,
      name: p.name,
      versions: p.versions.length,
      freesBytes: storedBytes(p),
    });
  }

  async erase(registerId: string, projectId: string): Promise<ErasePreview> {
    const preview = await this.previewErase(registerId, projectId);
    await this.wait(800);
    const register = this.owned(registerId);
    register.projects = register.projects.filter((p) => p.id !== projectId);
    this.changed(registerId);
    return preview;
  }
}
