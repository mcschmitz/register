import {
  EngineError,
  type ChangeCounts,
  type ChangePreview,
  type ConflictChoice,
  type CreateRegisterInput,
  type Engine,
  type EngineEvent,
  type FileChange,
  type FileProblem,
  type JoinRegisterInput,
  type Member,
  type NewFolder,
  type OnProgress,
  type ProjectDetail,
  type ProjectStatus,
  type ProjectSummary,
  type RegisterSummary,
  type SharePreview,
  type VersionInfo,
} from "./types";

// In-memory stand-in for the engine. It keeps real file lists per version and per local
// folder, so statuses, previews and conflicts follow the rules in docs/architecture.md.

interface FileState {
  size: number;
  /** Stands in for the content hash. */
  content: string;
  problem?: "link" | "unreadable" | "still-being-saved";
}

type Files = Map<string, FileState>;

interface VersionRecord {
  number: number;
  author: Member;
  createdAt: string;
  message: string;
  restoredFrom?: number;
  deleted: boolean;
  files: Files;
}

interface MockProject {
  id: string;
  name: string;
  versions: VersionRecord[];
  local: { base: number; files: Files } | null;
  activity: { member: Member; since: string }[];
  /** The next share loses the race against another member. */
  loseNextShareTo?: Member;
}

interface MockRegister {
  summary: Omit<RegisterSummary, "projectCount" | "needsAttention">;
  projects: MockProject[];
  newFolders: (NewFolder & { files: Files })[];
}

export interface MockOptions {
  scenario?: "demo" | "empty";
  /** Multiplies simulated transfer time; 0 finishes at once. */
  delayScale?: number;
}

export class MockEngine implements Engine {
  private registers: MockRegister[];
  private listeners = new Set<(event: EngineEvent) => void>();
  private readonly delayScale: number;
  private nextId = 1;

  constructor(options: MockOptions = {}) {
    this.delayScale = options.delayScale ?? 1;
    this.registers = options.scenario === "empty" ? [] : demoRegisters();
  }

  listRegisters(): Promise<RegisterSummary[]> {
    return this.settle(this.registers.map(registerSummary));
  }

  openStorageSetup(): Promise<void> {
    return this.settle(undefined);
  }

  async createRegister(input: CreateRegisterInput): Promise<RegisterSummary> {
    await this.wait(600);
    if (input.setupCode.trim().length < 12) {
      throw new EngineError("setup-code-invalid", "That setup code is not complete.");
    }
    const register: MockRegister = {
      summary: {
        id: this.id("reg"),
        name: input.name,
        folder: input.folder,
        me: { id: this.id("mem"), name: input.myName },
        isOwner: true,
        trashRetentionDays: 30,
      },
      projects: [],
      newFolders: [],
    };
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return registerSummary(register);
  }

  async joinRegister(input: JoinRegisterInput): Promise<RegisterSummary> {
    await this.wait(600);
    const code = input.inviteCode.trim();
    if (code.length < 20) {
      throw new EngineError("invite-code-invalid", "That invite code is not complete.");
    }
    if (code.startsWith("P") && !input.passphrase) {
      throw new EngineError("passphrase-wrong", "This invite code needs its passphrase.");
    }
    const register: MockRegister = {
      summary: {
        id: this.id("reg"),
        name: "Tour Rehearsals",
        folder: input.folder,
        me: { id: this.id("mem"), name: input.myName },
        isOwner: false,
        trashRetentionDays: 30,
      },
      projects: [
        project("Opening Set", [
          version(1, ALEX, hoursAgo(50), "Running order for the first half", {
            "Opening Set.als": file(4_800_000, "a"),
            "Samples/Imported/Crowd intro.wav": file(31_000_000, "a"),
          }),
        ]),
      ],
      newFolders: [],
    };
    this.registers.push(register);
    this.emit({ type: "registers-changed" });
    return registerSummary(register);
  }

  chooseFolder(): Promise<string | null> {
    return this.settle("/Users/mia/Music/Register");
  }

  listProjects(registerId: string): Promise<ProjectSummary[]> {
    return this.settle(this.register(registerId).projects.map(projectSummary));
  }

  getProject(registerId: string, projectId: string): Promise<ProjectDetail> {
    const p = this.project(registerId, projectId);
    const versions = [...p.versions].reverse().map((v) => versionInfo(p, v));
    const localFileChanges = p.local ? diff(versionFiles(p, p.local.base), p.local.files) : [];
    return this.settle({ ...projectSummary(p), versions, localFileChanges });
  }

  showInFileManager(): Promise<void> {
    return this.settle(undefined);
  }

  showBackups(): Promise<void> {
    return this.settle(undefined);
  }

  listNewFolders(registerId: string): Promise<NewFolder[]> {
    return this.settle(
      this.register(registerId).newFolders.map(({ name, fileCount, sizeBytes }) => ({
        name,
        fileCount,
        sizeBytes,
      })),
    );
  }

  previewAddProject(registerId: string, folderName: string): Promise<SharePreview> {
    const folder = this.newFolder(registerId, folderName);
    const changes = diff(new Map(), folder.files);
    return this.settle({
      nextVersion: 1,
      changes,
      uploadBytes: sum(changes),
      problems: problems(folder.files),
    });
  }

  async addProject(
    registerId: string,
    folderName: string,
    message: string,
    onProgress: OnProgress,
  ): Promise<ProjectSummary> {
    const register = this.register(registerId);
    const folder = this.newFolder(registerId, folderName);
    if (problems(folder.files).length > 0) {
      throw new EngineError("blocked-by-files", "Some files need your attention first.");
    }
    const changes = diff(new Map(), folder.files);
    await this.transfer("uploading", changes, onProgress);
    const p: MockProject = {
      id: this.id("prj"),
      name: folderName,
      versions: [
        {
          number: 1,
          author: register.summary.me,
          createdAt: now(),
          message,
          deleted: false,
          files: new Map(folder.files),
        },
      ],
      local: { base: 1, files: new Map(folder.files) },
      activity: [],
    };
    register.projects.push(p);
    register.newFolders = register.newFolders.filter((f) => f.name !== folderName);
    this.changed(registerId);
    return projectSummary(p);
  }

  async download(registerId: string, projectId: string, onProgress: OnProgress): Promise<void> {
    const p = this.project(registerId, projectId);
    const latest = latestVersion(p);
    await this.transfer("downloading", diff(new Map(), latest.files), onProgress);
    p.local = { base: latest.number, files: new Map(latest.files) };
    this.changed(registerId);
  }

  previewShare(registerId: string, projectId: string): Promise<SharePreview> {
    const p = this.project(registerId, projectId);
    const local = requireLocal(p);
    const changes = diff(versionFiles(p, local.base), local.files);
    return this.settle({
      nextVersion: latestVersion(p).number + 1,
      changes,
      uploadBytes: sum(changes.filter((c) => c.kind !== "removed")),
      problems: problems(local.files),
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
      throw new EngineError("newer-version-exists", "There is a newer version. Get it first.");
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
      files.set("Samples/Recorded/Backing vocals.wav", file(18_400_000, "race"));
      p.versions.push(
        version(p.versions.length + 1, winner, minutesAgo(1), "Backing vocals", files),
      );
      this.changed(registerId);
      throw new EngineError(
        "newer-version-exists",
        `${winner.name} shared a version a moment ago.`,
      );
    }
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.summary.me,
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

  previewUpdate(registerId: string, projectId: string): Promise<ChangePreview> {
    const p = this.project(registerId, projectId);
    return this.settle(updatePlan(p, {}).preview);
  }

  async update(
    registerId: string,
    projectId: string,
    choices: Record<string, ConflictChoice>,
    onProgress: OnProgress,
  ): Promise<void> {
    const p = this.project(registerId, projectId);
    const plan = updatePlan(p, choices);
    await this.transfer(
      "downloading",
      plan.preview.changes.filter((c) => c.kind !== "removed"),
      onProgress,
    );
    p.local = { base: latestVersion(p).number, files: plan.result };
    this.changed(registerId);
  }

  previewRestore(registerId: string, projectId: string, number: number): Promise<ChangePreview> {
    const p = this.project(registerId, projectId);
    return this.settle(restorePreview(p, number));
  }

  async restore(
    registerId: string,
    projectId: string,
    number: number,
    onProgress: OnProgress,
  ): Promise<VersionInfo> {
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const preview = restorePreview(p, number);
    await this.transfer(
      "downloading",
      preview.changes.filter((c) => c.kind !== "removed"),
      onProgress,
    );
    const files = new Map(versionFiles(p, number));
    const record: VersionRecord = {
      number: p.versions.length + 1,
      author: register.summary.me,
      createdAt: now(),
      message: `Back to version ${number}`,
      restoredFrom: number,
      deleted: false,
      files,
    };
    p.versions.push(record);
    p.local = { base: record.number, files: new Map(files) };
    this.changed(registerId);
    return versionInfo(p, record);
  }

  async freeUpSpace(registerId: string, projectId: string): Promise<void> {
    await this.wait(400);
    this.project(registerId, projectId).local = null;
    this.changed(registerId);
  }

  async moveToTrash(registerId: string, projectId: string): Promise<void> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    p.versions.push({
      number: p.versions.length + 1,
      author: register.summary.me,
      createdAt: now(),
      message: "Moved to the trash",
      deleted: true,
      files: new Map(),
    });
    this.changed(registerId);
  }

  async putBack(registerId: string, projectId: string): Promise<void> {
    await this.wait(400);
    const register = this.register(registerId);
    const p = this.project(registerId, projectId);
    const lastKept = [...p.versions].reverse().find((v) => !v.deleted);
    p.versions.push({
      number: p.versions.length + 1,
      author: register.summary.me,
      createdAt: now(),
      message: "Put back from the trash",
      restoredFrom: lastKept?.number,
      deleted: false,
      files: new Map(lastKept?.files),
    });
    const restored = latestVersion(p);
    if (p.local && diff(p.local.files, restored.files).length === 0) p.local.base = restored.number;
    this.changed(registerId);
  }

  subscribe(listener: (event: EngineEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private register(id: string): MockRegister {
    const register = this.registers.find((r) => r.summary.id === id);
    if (!register) throw new EngineError("unknown", "This register is not on this computer.");
    return register;
  }

  private project(registerId: string, projectId: string): MockProject {
    const p = this.register(registerId).projects.find((candidate) => candidate.id === projectId);
    if (!p) throw new EngineError("unknown", "This project is not in the register.");
    return p;
  }

  private newFolder(registerId: string, name: string) {
    const folder = this.register(registerId).newFolders.find((f) => f.name === name);
    if (!folder) throw new EngineError("unknown", "That folder is no longer there.");
    return folder;
  }

  private changed(registerId: string) {
    this.emit({ type: "projects-changed", registerId });
    this.emit({ type: "registers-changed" });
  }

  private emit(event: EngineEvent) {
    for (const listener of this.listeners) listener(event);
  }

  private id(prefix: string) {
    return `${prefix}-new-${this.nextId++}`;
  }

  private settle<T>(value: T): Promise<T> {
    return new Promise((resolve) => {
      setTimeout(() => {
        resolve(structuredClone(value));
      }, 60 * this.delayScale);
    });
  }

  private wait(ms: number) {
    return new Promise<void>((resolve) => setTimeout(resolve, ms * this.delayScale));
  }

  private async transfer(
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

function registerSummary(register: MockRegister): RegisterSummary {
  const live = register.projects.filter((p) => !latestVersion(p).deleted);
  return {
    ...register.summary,
    projectCount: live.length,
    needsAttention: live.filter((p) => {
      const status = statusOf(p);
      return status !== "up-to-date" && status !== "not-downloaded";
    }).length,
  };
}

function latestVersion(p: MockProject): VersionRecord {
  const latest = p.versions.at(-1);
  if (!latest) throw new EngineError("unknown", "This project has no versions.");
  return latest;
}

function versionFiles(p: MockProject, number: number): Files {
  return p.versions.find((v) => v.number === number)?.files ?? new Map<string, FileState>();
}

function requireLocal(p: MockProject) {
  if (!p.local) throw new EngineError("unknown", "This project is not on this computer.");
  return p.local;
}

function statusOf(p: MockProject): ProjectStatus {
  if (latestVersion(p).deleted) return "in-trash";
  if (!p.local) return "not-downloaded";
  const changed = diff(versionFiles(p, p.local.base), p.local.files).length > 0;
  const behind = p.local.base < latestVersion(p).number;
  if (changed && behind) return "local-changes-and-update";
  if (changed) return "local-changes";
  if (behind) return "update-available";
  return "up-to-date";
}

function projectSummary(p: MockProject): ProjectSummary {
  const latest = latestVersion(p);
  const status = statusOf(p);
  const shown = latest.deleted
    ? ([...p.versions].reverse().find((v) => !v.deleted) ?? latest)
    : latest;
  return {
    id: p.id,
    name: p.name,
    status,
    latest: versionInfo(p, shown),
    localVersion: p.local?.base,
    localChanges: p.local ? counts(diff(versionFiles(p, p.local.base), p.local.files)) : undefined,
    activity: p.activity,
    trashedAt: latest.deleted ? latest.createdAt : undefined,
  };
}

function versionInfo(p: MockProject, v: VersionRecord): VersionInfo {
  return {
    number: v.number,
    author: v.author,
    createdAt: v.createdAt,
    message: v.message,
    restoredFrom: v.restoredFrom,
    deleted: v.deleted,
    changes: counts(diff(versionFiles(p, v.number - 1), v.files)),
    sizeBytes: [...v.files.values()].reduce((total, f) => total + f.size, 0),
  };
}

function diff(from: Files, to: Files): FileChange[] {
  const changes: FileChange[] = [];
  for (const [path, f] of to) {
    const before = from.get(path);
    if (!before) changes.push({ path, kind: "added", sizeBytes: f.size });
    else if (before.content !== f.content)
      changes.push({ path, kind: "changed", sizeBytes: f.size });
  }
  for (const [path, f] of from) {
    if (!to.has(path)) changes.push({ path, kind: "removed", sizeBytes: f.size });
  }
  return changes.sort((a, b) => a.path.localeCompare(b.path));
}

function counts(changes: FileChange[]): ChangeCounts {
  return {
    added: changes.filter((c) => c.kind === "added").length,
    changed: changes.filter((c) => c.kind === "changed").length,
    removed: changes.filter((c) => c.kind === "removed").length,
  };
}

function sum(changes: FileChange[]) {
  return changes.reduce((total, c) => total + c.sizeBytes, 0);
}

function same(a: FileState | undefined, b: FileState | undefined) {
  return a?.content === b?.content;
}

/** The per-path rules for Update in docs/architecture.md. */
function updatePlan(p: MockProject, choices: Record<string, ConflictChoice>) {
  const local = requireLocal(p);
  const base = versionFiles(p, local.base);
  const latest = latestVersion(p);
  const remote = latest.files;
  const result: Files = new Map(local.files);
  const preview: ChangePreview = {
    targetVersion: latest.number,
    changes: [],
    backedUp: [],
    keptLocal: [],
    conflicts: [],
    downloadBytes: 0,
  };
  const paths = new Set([...base.keys(), ...local.files.keys(), ...remote.keys()]);
  for (const path of [...paths].sort()) {
    const b = base.get(path);
    const l = local.files.get(path);
    const r = remote.get(path);
    if (same(l, r)) continue;
    if (same(l, b)) {
      applyRemote(path, l, r, result, preview);
    } else if (same(r, b)) {
      preview.keptLocal.push(path);
    } else {
      preview.conflicts.push({ path, theirs: latest.author, mineModifiedAt: minutesAgo(35) });
      const choice = choices[path] ?? "keep-both";
      if (choice === "take-theirs") {
        preview.backedUp.push(path);
        applyRemote(path, l, r, result, preview);
      } else if (choice === "keep-both" && r && l) {
        result.set(conflictName(path, latest.author.name), l);
        result.set(path, r);
        preview.changes.push({ path, kind: "changed", sizeBytes: r.size });
        preview.downloadBytes += r.size;
      }
    }
  }
  return { preview, result };
}

function applyRemote(
  path: string,
  local: FileState | undefined,
  remote: FileState | undefined,
  result: Files,
  preview: ChangePreview,
) {
  if (remote) {
    result.set(path, remote);
    preview.changes.push({ path, kind: local ? "changed" : "added", sizeBytes: remote.size });
    preview.downloadBytes += remote.size;
  } else if (local) {
    result.delete(path);
    preview.changes.push({ path, kind: "removed", sizeBytes: local.size });
  }
}

function conflictName(path: string, member: string) {
  const dot = path.lastIndexOf(".");
  const date = new Date().toISOString().slice(0, 10);
  const suffix = ` (conflict, ${member}, ${date})`;
  return dot > path.lastIndexOf("/")
    ? path.slice(0, dot) + suffix + path.slice(dot)
    : path + suffix;
}

function restorePreview(p: MockProject, number: number): ChangePreview {
  const local = p.local?.files ?? new Map<string, FileState>();
  const base = p.local ? versionFiles(p, p.local.base) : new Map<string, FileState>();
  const target = versionFiles(p, number);
  const changes = diff(local, target);
  const unshared = new Set(diff(base, local).map((c) => c.path));
  return {
    targetVersion: number,
    changes,
    backedUp: changes.filter((c) => c.kind !== "added" && unshared.has(c.path)).map((c) => c.path),
    keptLocal: [],
    conflicts: [],
    downloadBytes: sum(changes.filter((c) => c.kind !== "removed")),
  };
}

const NOT_PORTABLE = /[<>:"\\|?*]|[. ]$/;

function problems(files: Files): FileProblem[] {
  const found: FileProblem[] = [];
  const byLowercase = new Map<string, string>();
  for (const [path, f] of [...files].sort(([a], [b]) => a.localeCompare(b))) {
    if (f.problem) found.push({ path, reason: f.problem });
    if (path.split("/").some((part) => NOT_PORTABLE.test(part))) {
      found.push({ path, reason: "name-not-portable" });
    }
    const other = byLowercase.get(path.toLowerCase());
    if (other) found.push({ path, reason: "differs-only-by-case", otherPath: other });
    byLowercase.set(path.toLowerCase(), path);
  }
  return found;
}

function now() {
  return new Date().toISOString();
}

function minutesAgo(minutes: number) {
  return new Date(Date.now() - minutes * 60_000).toISOString();
}

function hoursAgo(hours: number) {
  return minutesAgo(hours * 60);
}

function daysAgo(days: number) {
  return hoursAgo(days * 24);
}

function file(size: number, content: string): FileState {
  return { size, content };
}

function version(
  number: number,
  author: Member,
  createdAt: string,
  message: string,
  files: Record<string, FileState> | Files,
  extra: Partial<VersionRecord> = {},
): VersionRecord {
  const map = files instanceof Map ? files : new Map(Object.entries(files));
  return { number, author, createdAt, message, deleted: false, files: map, ...extra };
}

let projectCounter = 0;

function project(
  name: string,
  versions: VersionRecord[],
  local: "latest" | "none" | { base: number; edit?: (files: Files) => void } = "latest",
  extra: Partial<MockProject> = {},
): MockProject {
  const p: MockProject = {
    id: `prj-${++projectCounter}`,
    name,
    versions,
    local: null,
    activity: [],
    ...extra,
  };
  if (local !== "none") {
    const base = local === "latest" ? latestVersion(p).number : local.base;
    const files = new Map(versionFiles(p, base));
    if (local !== "latest") local.edit?.(files);
    p.local = { base, files };
  }
  return p;
}

/** Builds each version from the previous one by applying `edits`. */
function history(
  steps: [Member, string, string, Record<string, FileState | null>, Partial<VersionRecord>?][],
): VersionRecord[] {
  const versions: VersionRecord[] = [];
  let files: Files = new Map();
  steps.forEach(([author, createdAt, message, edits, extra], index) => {
    files = new Map(files);
    for (const [path, f] of Object.entries(edits)) {
      if (f) files.set(path, f);
      else files.delete(path);
    }
    versions.push(version(index + 1, author, createdAt, message, files, extra));
  });
  return versions;
}

const ME: Member = { id: "mem-mia", name: "Mia" };
const ALEX: Member = { id: "mem-alex", name: "Alex" };
const SAM: Member = { id: "mem-sam", name: "Sam" };
const JO: Member = { id: "mem-jo", name: "Jo" };
const LENA: Member = { id: "mem-lena", name: "Lena" };

function demoRegisters(): MockRegister[] {
  projectCounter = 0;
  const midnight = history([
    [
      ME,
      daysAgo(21),
      "First sketch",
      {
        "Midnight Drive.als": file(2_100_000, "1"),
        "Samples/Imported/Kick 808.wav": file(1_200_000, "1"),
        "Samples/Imported/Rhodes loop.wav": file(14_600_000, "1"),
      },
    ],
    [
      ALEX,
      daysAgo(18),
      "Bass line and drums",
      {
        "Midnight Drive.als": file(2_400_000, "2"),
        "Samples/Recorded/Bass DI.wav": file(48_300_000, "2"),
      },
    ],
    [
      SAM,
      daysAgo(12),
      "Guide vocals",
      {
        "Midnight Drive.als": file(2_600_000, "3"),
        "Samples/Recorded/Vocals take 1.wav": file(52_000_000, "3"),
        "Samples/Recorded/Vocals take 2.wav": file(51_200_000, "3"),
      },
    ],
    [
      ME,
      daysAgo(9),
      "Arrangement for the second chorus",
      {
        "Midnight Drive.als": file(2_700_000, "4"),
      },
    ],
    [
      JO,
      daysAgo(6),
      "Synth pads, removed the old Rhodes loop",
      {
        "Midnight Drive.als": file(2_900_000, "5"),
        "Samples/Imported/Rhodes loop.wav": null,
        "Samples/Processed/Freeze/Pad freeze.wav": file(36_500_000, "5"),
      },
    ],
    [
      ME,
      daysAgo(2),
      "Tightened the drums",
      {
        "Midnight Drive.als": file(2_950_000, "6"),
      },
    ],
    [
      ALEX,
      hoursAgo(1.2),
      "Re-recorded the bridge vocals",
      {
        "Midnight Drive.als": file(3_100_000, "7"),
        "Samples/Recorded/Vocals bridge.wav": file(44_800_000, "7"),
        "Samples/Recorded/Vocals take 2.wav": null,
      },
    ],
  ]);

  const paperBoats = history([
    [
      SAM,
      daysAgo(30),
      "Demo from the rehearsal room",
      {
        "Paper Boats.als": file(1_800_000, "1"),
        "Samples/Recorded/Room mic.wav": file(120_000_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(14),
      "Cleaned up the intro",
      {
        "Paper Boats.als": file(1_900_000, "2"),
      },
    ],
    [
      SAM,
      daysAgo(3),
      "New ending",
      {
        "Paper Boats.als": file(2_000_000, "3"),
        "Samples/Recorded/Ending guitar.wav": file(26_000_000, "3"),
      },
    ],
  ]);

  const glasshouse = history([
    [
      JO,
      daysAgo(40),
      "Started from the voice memo",
      {
        "Glasshouse.als": file(1_500_000, "1"),
        "Samples/Imported/Voice memo.m4a": file(3_200_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(33),
      "Drums and bass",
      {
        "Glasshouse.als": file(1_900_000, "2"),
        "Samples/Recorded/Bass.wav": file(40_100_000, "2"),
      },
    ],
    [
      ALEX,
      daysAgo(20),
      "Guitar overdubs",
      {
        "Glasshouse.als": file(2_200_000, "3"),
        "Samples/Recorded/Guitar L.wav": file(38_000_000, "3"),
        "Samples/Recorded/Guitar R.wav": file(38_200_000, "3"),
      },
    ],
    [
      JO,
      daysAgo(11),
      "Strings",
      {
        "Glasshouse.als": file(2_500_000, "4"),
        "Samples/Imported/Strings.wav": file(61_000_000, "4"),
      },
    ],
    [
      JO,
      hoursAgo(4),
      "Mix pass: levels and reverb sends",
      {
        "Glasshouse.als": file(2_550_000, "5"),
        "Samples/Processed/Consolidate/Strings print.wav": file(30_200_000, "5"),
      },
    ],
  ]);

  const northern = history([
    [ALEX, daysAgo(90), "Idea from soundcheck", { "Northern Lights.als": file(900_000, "1") }],
    [ALEX, daysAgo(88), "Chords", { "Northern Lights.als": file(1_100_000, "2") }],
    [
      ME,
      daysAgo(80),
      "Lyrics demo",
      {
        "Northern Lights.als": file(1_300_000, "3"),
        "Samples/Recorded/Demo vocal.wav": file(47_000_000, "3"),
      },
    ],
    [
      SAM,
      daysAgo(64),
      "Full band take",
      {
        "Northern Lights.als": file(1_700_000, "4"),
        "Samples/Recorded/Band take.wav": file(410_000_000, "4"),
      },
    ],
    [JO, daysAgo(50), "Tried a faster tempo", { "Northern Lights.als": file(1_750_000, "5") }],
    [
      ME,
      daysAgo(49),
      "Back to version 4",
      { "Northern Lights.als": file(1_700_000, "4") },
      {
        restoredFrom: 4,
      },
    ],
    [
      ALEX,
      daysAgo(30),
      "Final vocals",
      {
        "Northern Lights.als": file(1_900_000, "7"),
        "Samples/Recorded/Lead vocal comp.wav": file(56_000_000, "7"),
        "Samples/Recorded/Demo vocal.wav": null,
      },
    ],
    [
      JO,
      daysAgo(8),
      "Mix v2 for the label",
      {
        "Northern Lights.als": file(1_950_000, "8"),
        "Bounces/Northern Lights mix v2.wav": file(88_000_000, "8"),
      },
    ],
  ]);

  const velvet = history([
    [
      ME,
      daysAgo(5),
      "Piano idea",
      {
        "Velvet Hour.als": file(800_000, "1"),
        "Samples/Recorded/Piano.wav": file(32_000_000, "1"),
      },
    ],
    [
      ALEX,
      daysAgo(4),
      "Brushes on the snare",
      {
        "Velvet Hour.als": file(950_000, "2"),
        "Samples/Recorded/Brushes.wav": file(29_000_000, "2"),
      },
    ],
  ]);

  const summerEp = history([
    [
      JO,
      daysAgo(60),
      "Masters from the studio",
      {
        "Summer EP.als": file(3_400_000, "1"),
        "Masters/01 Sunburn.wav": file(980_000_000, "1"),
        "Masters/02 Low Tide.wav": file(1_100_000_000, "1"),
        "Masters/03 Ferris Wheel.wav": file(1_050_000_000, "1"),
        "Masters/04 Last Train.wav": file(1_090_000_000, "1"),
      },
    ],
    [
      JO,
      daysAgo(45),
      "Louder master for Low Tide",
      {
        "Masters/02 Low Tide.wav": file(1_100_000_000, "2"),
      },
    ],
  ]);

  const oldJam = history([
    [
      SAM,
      daysAgo(200),
      "Jam, 3 March",
      {
        "Old Jam Sessions.als": file(1_200_000, "1"),
        "Samples/Recorded/Jam.wav": file(650_000_000, "1"),
      },
    ],
    [JO, daysAgo(3), "Moved to the trash", {}, { deleted: true, files: new Map() }],
  ]);

  const band: MockRegister = {
    summary: {
      id: "reg-night-owls",
      name: "The Night Owls",
      folder: "/Users/mia/Music/The Night Owls",
      me: ME,
      isOwner: true,
      trashRetentionDays: 30,
    },
    projects: [
      project(
        "Midnight Drive",
        midnight,
        { base: 6 },
        {
          activity: [{ member: SAM, since: minutesAgo(48) }],
        },
      ),
      project(
        "Paper Boats",
        paperBoats,
        {
          base: 3,
          edit: (files) => {
            files.set("Paper Boats.als", file(2_100_000, "mine"));
            files.set("Samples/Recorded/Harmony take 4.wav", file(22_700_000, "mine"));
          },
        },
        { loseNextShareTo: SAM },
      ),
      project("Glasshouse", glasshouse, {
        base: 4,
        edit: (files) => {
          files.set("Glasshouse.als", file(2_600_000, "mine"));
          files.set("Samples/Recorded/Tambourine.wav", file(9_800_000, "mine"));
        },
      }),
      project("Velvet Hour", velvet, {
        base: 2,
        edit: (files) => {
          files.set("Velvet Hour.als", file(1_000_000, "mine"));
          files.set("Samples/Recorded/Upright bass.wav", file(27_300_000, "mine"));
          files.delete("Samples/Recorded/Brushes.wav");
        },
      }),
      project("Northern Lights", northern, "latest", {
        activity: [{ member: ALEX, since: hoursAgo(2.5) }],
      }),
      project("Summer EP Masters", summerEp, "none"),
      project("Old Jam Sessions", oldJam, { base: 1 }),
    ],
    newFolders: [
      {
        name: "Untitled Idea 12",
        fileCount: 3,
        sizeBytes: 41_600_000,
        files: new Map([
          ["Untitled Idea 12.als", file(700_000, "n")],
          ["Samples/Recorded/Hum.wav", file(12_400_000, "n")],
          ["Samples/Recorded/Guitar idea.wav", file(28_500_000, "n")],
        ]),
      },
      {
        name: "Sketches for May",
        fileCount: 6,
        sizeBytes: 43_300_000,
        files: new Map([
          ["Sketches for May.als", file(900_000, "s")],
          ["Samples/Loops", { size: 0, content: "s", problem: "link" }],
          [
            "Samples/Recorded/Take 2.wav",
            { size: 24_400_000, content: "s", problem: "still-being-saved" },
          ],
          ["Samples/Kick.wav", file(1_000_000, "s")],
          ["Samples/kick.wav", file(1_000_000, "t")],
          ["Samples/Bass: low?.wav", file(16_000_000, "s")],
        ]),
      },
    ],
  };

  const film = history([
    [
      LENA,
      daysAgo(10),
      "Cue list and temp score",
      {
        "Reel 1.als": file(2_200_000, "1"),
        "Picture/Reel 1 lowres.mov": file(740_000_000, "1"),
      },
    ],
    [
      ME,
      daysAgo(7),
      "Piano themes for reel 1",
      {
        "Reel 1.als": file(2_500_000, "2"),
        "Samples/Recorded/Piano theme.wav": file(64_000_000, "2"),
      },
    ],
  ]);

  const score: MockRegister = {
    summary: {
      id: "reg-film",
      name: "Lena’s Film Score",
      folder: "/Users/mia/Music/Lena Film Score",
      me: ME,
      isOwner: false,
      trashRetentionDays: 30,
    },
    projects: [
      project("Reel 1", film),
      project(
        "Reel 2",
        film.slice(0, 1).map((v) => ({ ...v })),
      ),
    ],
    newFolders: [],
  };

  return [band, score];
}
