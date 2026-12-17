import type { BackupInfo, FileChange, OnProgress } from "../projectTypes";
import type { RegisterEntry } from "../registerTypes";
import { EngineError, type EngineEvent, type SharedVersion } from "../types";
import { type MockProject, type MockRegister, daysAgo, file, now, version } from "./model";
import { latestVersion, sum } from "./rules";
import { ALEX, COMPUTER_NAME, SAM, demoRegisters } from "./sampleData";

interface MockOptions {
  scenario?: "demo" | "empty";
  /** Multiplies simulated transfer time; 0 finishes at once. */
  delayScale?: number;
  trial?: boolean;
  /** A newer version the update check finds. */
  newerVersion?: string;
  /** Others start and share work a few seconds after the start, as the monitor would report. */
  simulateOthers?: boolean;
  /** A downloaded project's folder was renamed. */
  missingFolder?: boolean;
  /** A downloaded project's folder was missing and came back with other files. */
  returnedFolder?: boolean;
  /** The owner's main register keeps its files with Amazon Web Services. */
  amazon?: boolean;
}

/** What every part of the stand-in shares. Each part extends the one before it, from
 * `MockRegisters` to `MockEngine`, so each file holds one area of the engine. */
export class MockBase {
  protected registers: MockRegister[];
  protected unavailable: Extract<RegisterEntry, { state: "unavailable" }>[];
  protected listeners = new Set<(event: EngineEvent) => void>();
  protected readonly delayScale: number;
  protected readonly trial: boolean;
  protected readonly newerVersion: string | undefined;
  private nextId = 1;

  constructor(options: MockOptions = {}) {
    this.delayScale = options.delayScale ?? 1;
    this.trial = options.trial ?? false;
    this.newerVersion = options.newerVersion;
    const demo = options.scenario !== "empty";
    this.registers = demo ? demoRegisters() : [];
    if (demo && options.simulateOthers) this.simulateOthers();
    if (demo && options.missingFolder) this.renameAFolder();
    if (demo && options.returnedFolder) this.returnAFolder();
    if (demo && options.amazon) this.keepStudioAtAmazon();
    this.unavailable = demo
      ? [
          {
            state: "unavailable",
            folder: "/Volumes/Backup Drive/Studio Archive",
            reason: "folder-missing",
            message:
              "This folder isn’t a register folder. If you moved the register, choose where it is now.",
          },
          {
            state: "unavailable",
            folder: "/Users/mia/Registers/Spring Catalogue",
            reason: "no-access",
            message:
              "This computer no longer has access to this register. Ask the owner for a new invite code and join again.",
          },
          {
            state: "unavailable",
            folder: "/Users/mia/Registers/Tour Mixes",
            reason: "owner-access-lost",
            message:
              "This computer no longer has your owner access to this register. Replace it with a new setup code; your files and members stay as they are.",
          },
        ]
      : [];
  }

  private keepStudioAtAmazon() {
    const studio = this.registers[0];
    if (!studio) return;
    studio.info.storage = { provider: "amazon", name: "register-hl4k3x9q2mzb", host: null };
    studio.ownerDevices = [
      { id: "o-k3x9q2mzab", name: COMPUTER_NAME, added: daysAgo(214), thisComputer: true },
      { id: "o-7tq4w8n2cd", name: "Studio iMac", added: daysAgo(38), thisComputer: false },
    ];
  }

  /** "Ferry Documentary" was renamed "Ferry Documentary (my edit)" in the register folder. */
  private renameAFolder() {
    const studio = this.registers[0];
    const p = studio?.projects.find((project) => project.name === "Ferry Documentary");
    if (!studio || !p?.local) return;
    p.folderMissing = true;
    const files = new Map(p.local.files);
    files.set("Notes for the edit.txt", file(6_000, "notes"));
    studio.newFolders.unshift({
      name: "Ferry Documentary (my edit)",
      fileCount: files.size,
      sizeBytes: [...files.values()].reduce((total, f) => total + f.size, 0),
      files,
    });
  }

  /** "Northern Lights" was missing and came back as an older copy with an edited project file,
   * a note of its own and without the latest version's newest file. */
  private returnAFolder() {
    const p = this.registers[0]?.projects.find((project) => project.name === "Northern Lights");
    if (!p?.local) return;
    const files = new Map(p.local.files);
    const paths = [...files.keys()].sort();
    const edited = paths.find((path) => /\.(als|indd|prproj)$/.test(path)) ?? paths[0];
    const lacking = paths.filter((path) => path !== edited).at(-1);
    if (edited) files.set(edited, file((files.get(edited)?.size ?? 0) + 40_000, "copy"));
    if (lacking) files.delete(lacking);
    files.set("Notes from the trip.txt", file(4_000, "copy"));
    p.returned = files;
  }

  /** You start changing a project Sam is changing, then Alex and Sam share new versions. */
  private simulateOthers() {
    const studio = this.registers[0];
    if (!studio) return;
    const named = (name: string) => studio.projects.find((p) => p.name === name);
    setTimeout(() => {
      const midnight = named("Midnight Drive");
      if (!midnight?.local) return;
      midnight.local.files.set("Midnight Drive.als", file(2_300_000, "mine"));
      const project = midnight.id;
      const others = structuredClone(midnight.activity);
      this.emit({
        type: "activity",
        register: studio.info.id,
        update: { type: "local-changes", project, hasChanges: true, others },
      });
      this.emit({
        type: "notice",
        register: studio.info.id,
        notice: { kind: "both-changing", project, name: midnight.name, others },
      });
    }, 1500 * this.delayScale);
    setTimeout(() => {
      const shared: SharedVersion[] = [];
      for (const [name, author, message] of [
        ["Northern Lights", ALEX, "Warmer pads in the chorus"],
        ["Velvet Hour", SAM, ""],
      ] as const) {
        const p = named(name);
        if (!p) continue;
        const latest = latestVersion(p);
        const files = new Map(latest.files);
        files.set(`${name}.als`, file(1_200_000, `${author.id}-${latest.number + 1}`));
        p.versions.push(version(latest.number + 1, author, now(), message, files));
        shared.push({
          project: p.id,
          name,
          number: latest.number + 1,
          author,
          message,
          deleted: false,
        });
      }
      const local = (id: string) => studio.projects.find((p) => p.id === id)?.local?.base ?? 0;
      this.emit({
        type: "activity",
        register: studio.info.id,
        update: {
          type: "polled",
          latestChanged: shared.map((v) => ({ project: v.project, latest: v.number })),
          newerVersions: shared.map((v) => ({
            project: v.project,
            localVersion: local(v.project),
            latest: v.number,
          })),
          activityChanged: [],
        },
      });
      this.emit({
        type: "notice",
        register: studio.info.id,
        notice: { kind: "new-versions", versions: shared },
      });
    }, 4000 * this.delayScale);
  }

  protected backup(register: MockRegister, p: MockProject, paths: string[]): BackupInfo | null {
    if (paths.length === 0 || !p.local) return null;
    const createdAt = now();
    const id = createdAt.replaceAll(":", "-");
    const backup: BackupInfo = {
      id,
      createdAt,
      folder: `${register.info.folder}/.register/backups/${id}`,
      files: paths.map((path) => `${p.name}/${path}`),
      sizeBytes: paths.reduce((total, path) => total + (p.local?.files.get(path)?.size ?? 0), 0),
    };
    register.backups.push(backup);
    return backup;
  }

  protected register(id: string): MockRegister {
    const register = this.registers.find((r) => r.info.id === id);
    if (!register) throw new EngineError("register-not-open", "This register isn’t open.");
    return register;
  }

  protected owned(id: string): MockRegister {
    const register = this.register(id);
    if (!register.info.isOwner) {
      throw new EngineError("not-owner", "Only the owner of the register can do this.");
    }
    return register;
  }

  protected project(registerId: string, projectId: string): MockProject {
    const p = this.register(registerId).projects.find((candidate) => candidate.id === projectId);
    if (!p)
      throw new EngineError("project-not-found", "This project isn’t in the register anymore.");
    return p;
  }

  protected changed(registerId: string) {
    this.emit({ type: "projects-changed", register: registerId });
  }

  protected emit(event: EngineEvent) {
    for (const listener of this.listeners) listener(event);
  }

  protected id(prefix: string) {
    return `${prefix}-new-${this.nextId++}`;
  }

  protected settle<T>(value: T): Promise<T> {
    return new Promise((resolve) => {
      setTimeout(() => {
        resolve(structuredClone(value));
      }, 60 * this.delayScale);
    });
  }

  protected wait(ms: number) {
    return new Promise<void>((resolve) => setTimeout(resolve, ms * this.delayScale));
  }

  protected async transfer(
    phase: "uploading" | "downloading",
    files: FileChange[],
    onProgress: OnProgress,
  ) {
    const totalBytes = sum(files);
    const totalFiles = files.length;
    onProgress({ phase: "preparing", doneBytes: 0, totalBytes, doneFiles: 0, totalFiles });
    await this.wait(500);
    const steps = this.delayScale === 0 ? 1 : 30;
    for (let step = 1; step <= steps; step++) {
      const doneBytes = Math.round((totalBytes * step) / steps);
      let doneFiles = 0;
      let running = 0;
      for (const f of files) {
        running += f.sizeBytes;
        if (running <= doneBytes) doneFiles++;
      }
      onProgress({ phase, doneBytes, totalBytes, doneFiles, totalFiles });
      await this.wait(Math.min(250, 40 + totalBytes / 2e7));
    }
    onProgress({
      phase: "finishing",
      doneBytes: totalBytes,
      totalBytes,
      doneFiles: totalFiles,
      totalFiles,
    });
    await this.wait(400);
  }
}
