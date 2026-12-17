import type {
  AbsentAnswer,
  AddingProject,
  Applied,
  ConflictChoice,
  FolderComparison,
  NewFolder,
  OnProgress,
  Progress,
  ProjectDetail,
  ProjectList,
  ProjectSummary,
  SharePreview,
} from "../projectTypes";
import { EngineError } from "../types";
import { type MockAdding, type MockProject, now } from "./model";
import { MockRegisters } from "./registers";
import {
  addingProject,
  diff,
  folderPlan,
  latestVersion,
  liveSets,
  newFolders,
  problems,
  projectSummary,
  sum,
  versionFiles,
  versionInfo,
} from "./rules";

export class MockProjects extends MockRegisters {
  /** Projects whose folder comparison was asked to stop. */
  private stopComparing = new Set<string>();
  /** Adds take turns, as in the engine. */
  private addTurn: Promise<unknown> = Promise.resolve();

  listProjects(registerId: string): Promise<ProjectList> {
    const register = this.register(registerId);
    return this.settle({
      projects: register.projects.map((p) => projectSummary(register, p)),
      unreadable: register.unreadable,
      adding: register.adding.map((a) => addingProject(register, a)),
    });
  }

  async getProject(registerId: string, projectId: string): Promise<ProjectDetail> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const unreadable = new Set(p.unreadable);
    const versions = [...p.versions]
      .reverse()
      .filter((v) => !unreadable.has(v.number))
      .map((v) => versionInfo(p, v));
    const unreadableVersions = [...unreadable].map((number) => ({
      number,
      publishedAt: p.versions[number - 1]?.createdAt ?? now(),
      reason: "it was shared by a newer version of Register",
    }));
    const seen = p.folderMissing || p.returned ? null : p.local;
    const localFileChanges = seen ? diff(versionFiles(p, seen.base), seen.files) : [];
    return this.settle({
      ...projectSummary(register, p),
      versions,
      unreadableVersions,
      localFileChanges,
      problems: seen ? problems(seen.files) : [],
    });
  }

  listNewFolders(registerId: string): Promise<NewFolder[]> {
    return this.settle(newFolders(this.register(registerId)));
  }

  listFoldersFor(registerId: string, projectId: string): Promise<NewFolder[]> {
    const folders = newFolders(this.register(registerId));
    const holding = (folder: NewFolder) => (folder.missingProjectId === projectId ? 0 : 1);
    return this.settle([...folders].sort((a, b) => holding(a) - holding(b)));
  }

  previewAddProject(registerId: string, folderName: string): Promise<SharePreview> {
    const folder = this.newFolder(registerId, folderName);
    const changes = diff(new Map(), folder.files);
    return this.settle({
      nextVersion: 1,
      changes,
      uploadBytes: sum(changes),
      problems: problems(folder.files),
      warnings: folder.warnings ?? [],
      liveSets: liveSets(folder.files),
    });
  }

  startAdd(registerId: string, folderName: string, message: string): Promise<AddingProject> {
    const register = this.register(registerId);
    const folder = this.newFolder(registerId, folderName);
    const adding: MockAdding = {
      id: this.id("prj"),
      message,
      folder,
      stored: 0,
      cancelled: false,
    };
    register.adding.push(adding);
    register.newFolders = register.newFolders.filter((f) => f !== folder);
    this.changed(registerId);
    return this.settle(addingProject(register, adding));
  }

  async continueAdd(
    registerId: string,
    projectId: string,
    onProgress: OnProgress,
  ): Promise<ProjectSummary> {
    const register = this.register(registerId);
    const adding = register.adding.find((a) => a.id === projectId);
    if (!adding) throw new EngineError("project-not-found", "This project isn’t being added.");
    onProgress({ phase: "waiting", doneBytes: 0, totalBytes: 0, doneFiles: 0, totalFiles: 0 });
    const before = this.addTurn;
    let done = () => {};
    this.addTurn = new Promise<void>((resolve) => (done = resolve));
    try {
      await before;
      await this.upload(adding, onProgress);
    } finally {
      done();
    }
    const files = adding.folder.files;
    if (problems(files).length > 0) {
      throw new EngineError("blocked-by-files", "Some files need your attention first.");
    }
    const p: MockProject = {
      id: adding.id,
      name: adding.folder.name,
      versions: [
        {
          number: 1,
          author: register.info.me,
          createdAt: now(),
          message: adding.message,
          deleted: false,
          files: new Map(files),
        },
      ],
      local: { base: 1, files: new Map(files) },
      activity: [],
    };
    register.projects.push(p);
    register.adding = register.adding.filter((a) => a !== adding);
    this.changed(registerId);
    return projectSummary(register, p);
  }

  cancelAdd(registerId: string, projectId: string): Promise<boolean> {
    const register = this.register(registerId);
    const adding = register.adding.find((a) => a.id === projectId);
    if (!adding) return this.settle(!register.projects.some((p) => p.id === projectId));
    adding.cancelled = true;
    register.adding = register.adding.filter((a) => a !== adding);
    register.newFolders.push(adding.folder);
    register.newFolders.sort((a, b) => a.name.localeCompare(b.name));
    this.changed(registerId);
    return this.settle(true);
  }

  /** Sends about 6 MB a second, so progress, waiting and cancelling can be watched. */
  private async upload(adding: MockAdding, onProgress: OnProgress) {
    const cancelled = () => {
      if (adding.cancelled) throw new EngineError("cancelled", "Sharing this project was stopped.");
    };
    cancelled();
    const totalBytes = adding.folder.sizeBytes;
    const totalFiles = adding.folder.fileCount;
    const report = (phase: Progress["phase"], doneBytes: number) => {
      const doneFiles = Math.min(totalFiles, Math.floor((totalFiles * doneBytes) / totalBytes));
      onProgress({ phase, doneBytes, totalBytes, doneFiles, totalFiles });
    };
    report("preparing", 0);
    await this.wait(800);
    let done = adding.stored;
    report("uploading", done);
    while (done < totalBytes) {
      await this.wait(250);
      cancelled();
      done = this.delayScale === 0 ? totalBytes : Math.min(totalBytes, done + 1_500_000);
      if (adding.folder.dropsConnection && done > totalBytes * 0.4) {
        adding.folder.dropsConnection = false;
        adding.stored = done;
        throw new EngineError(
          "offline",
          "Register can’t reach the online storage. Check the internet connection and try again.",
        );
      }
      report("uploading", done);
    }
    report("finishing", totalBytes);
    await this.wait(400);
    cancelled();
  }

  async download(registerId: string, projectId: string, onProgress: OnProgress): Promise<Applied> {
    const p = this.project(registerId, projectId);
    const latest = latestVersion(p);
    await this.transfer("downloading", diff(new Map(), latest.files), onProgress);
    p.local = { base: latest.number, files: new Map(latest.files) };
    p.folderMissing = false;
    this.changed(registerId);
    return { version: latest.number, backup: null };
  }

  async compareFolder(
    registerId: string,
    projectId: string,
    folder: string | null,
    onProgress: OnProgress,
  ): Promise<FolderComparison> {
    const p = this.project(registerId, projectId);
    const existing = this.comparedFiles(registerId, p, folder);
    if (!existing) {
      throw new EngineError("folder-not-found", `There’s no folder “${p.name}” to compare.`);
    }
    this.stopComparing.delete(projectId);
    const files = [...existing.values()];
    const totalBytes = files.reduce((all, f) => all + f.size, 0);
    const totalFiles = files.length;
    onProgress({ phase: "preparing", doneBytes: 0, totalBytes, doneFiles: 0, totalFiles });
    await this.wait(300);
    const steps = this.delayScale === 0 ? 1 : 40;
    for (let step = 1; step <= steps; step++) {
      if (this.stopComparing.delete(projectId)) {
        throw new EngineError("cancelled", "This was stopped before anything changed.");
      }
      const doneBytes = Math.round((totalBytes * step) / steps);
      const doneFiles = Math.round((totalFiles * step) / steps);
      onProgress({ phase: "reading", doneBytes, totalBytes, doneFiles, totalFiles });
      await this.wait(120);
    }
    const me = this.register(registerId).info.me;
    const comparison = folderPlan(p, existing, {}, null, folder, me).comparison;
    if (comparison.folderReturned && p.local && diff(p.local.files, existing).length === 0) {
      this.connect(registerId, p, folder);
      return { ...comparison, reconnected: true };
    }
    return comparison;
  }

  /** The files of the folder a comparison of `p` reads, if there is one. */
  private comparedFiles(registerId: string, p: MockProject, folder: string | null) {
    if (folder !== null) {
      if (!p.folderMissing) return undefined;
      return this.register(registerId).newFolders.find((f) => f.name === folder)?.files;
    }
    return p.local && !p.returned ? undefined : (p.returned ?? p.existing);
  }

  /** Makes the folder that came back, or `folder`, the project's folder again. */
  private connect(registerId: string, p: MockProject, folder: string | null) {
    const register = this.register(registerId);
    p.returned = undefined;
    if (folder !== null) {
      p.folderMissing = false;
      p.folderName = folder;
      register.newFolders = register.newFolders.filter((f) => f.name !== folder);
    }
    this.changed(registerId);
  }

  cancelCompare(_registerId: string, projectId: string): Promise<void> {
    this.stopComparing.add(projectId);
    return this.settle(undefined);
  }

  async useFolder(
    registerId: string,
    projectId: string,
    targetVersion: number,
    shown: string,
    choices: Record<string, ConflictChoice>,
    answer: AbsentAnswer | null,
    folder: string | null,
    onProgress: OnProgress,
  ): Promise<Applied> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const existing = this.comparedFiles(registerId, p, folder);
    if (!existing) {
      throw new EngineError("already-downloaded", "This project is already on this computer.");
    }
    const absent = answer?.choice ?? null;
    const plan = folderPlan(p, existing, choices, absent, folder, register.info.me);
    if (plan.comparison.shown !== shown) {
      throw new EngineError(
        "changed-since-compared",
        `The folder “${plan.comparison.folder}” changed after it was compared. Compare it again.`,
      );
    }
    const lacking = plan.comparison.onlyShared.map((f) => f.path).join("\n");
    if (answer && plan.comparison.folderReturned && answer.files.join("\n") !== lacking) {
      throw new EngineError(
        "absent-files-changed",
        "The files missing from the folder changed since it was compared. Compare it again.",
      );
    }
    if (plan.comparison.folderReturned && plan.comparison.onlyShared.length > 0 && !absent) {
      throw new EngineError(
        "absent-files-not-chosen",
        "Choose whether the files missing from the folder come back or stay removed.",
      );
    }
    await this.transfer("downloading", plan.written, onProgress);
    p.local = { base: targetVersion, files: plan.result };
    p.existing = undefined;
    this.connect(registerId, p, folder);
    const backup = this.backup(register, p, plan.backedUp);
    this.changed(registerId);
    return { version: targetVersion, backup };
  }

  private newFolder(registerId: string, name: string) {
    const folder = this.register(registerId).newFolders.find((f) => f.name === name);
    if (!folder) throw new EngineError("folder-not-found", "That folder is no longer there.");
    return folder;
  }
}
