import type { Member } from "../memberTypes";
import type {
  AbsentFiles,
  AddingProject,
  ChangeCounts,
  ChangePreview,
  Conflict,
  ConflictChoice,
  FileChange,
  FileProblem,
  FolderComparison,
  LiveSetInfo,
  NewFolder,
  ProjectStatus,
  ProjectSummary,
  VersionInfo,
} from "../projectTypes";
import { EngineError } from "../types";
import {
  type FileState,
  type Files,
  type MockAdding,
  type MockProject,
  type MockRegister,
  type VersionRecord,
  daysAgo,
  minutesAgo,
} from "./model";

function erasedOn(marker: VersionRecord): string | null {
  const days = marker.trashDays === undefined ? 30 : marker.trashDays;
  if (days === null) return null;
  return new Date(Date.parse(marker.createdAt) + days * 86_400_000).toISOString();
}

/** Distinct content across all versions, as the online storage keeps it. */
export function storedBytes(p: MockProject): number {
  const seen = new Map<string, number>();
  for (const v of p.versions) {
    for (const [path, f] of v.files) seen.set(`${path}\u0000${f.content}`, f.size);
  }
  return [...seen.values()].reduce((total, size) => total + size, 0);
}

export function latestVersion(p: MockProject): VersionRecord {
  const latest = p.versions.at(-1);
  if (!latest) throw new EngineError("unknown", "This project has no versions.");
  return latest;
}

export function newFolders(register: MockRegister): NewFolder[] {
  const missing = register.projects.filter((p) => p.folderMissing && p.local);
  return register.newFolders.map(({ name, fileCount, sizeBytes, files }) => {
    const project = missing.find((p) => {
      const recorded = versionFiles(p, p.local?.base ?? 0);
      return recorded.size > 0 && [...recorded.keys()].every((path) => files.has(path));
    });
    return {
      name,
      fileCount,
      sizeBytes,
      missingProject: project?.name ?? null,
      missingProjectId: project?.id ?? null,
    };
  });
}

export function versionFiles(p: MockProject, number: number): Files {
  return p.versions.find((v) => v.number === number)?.files ?? new Map<string, FileState>();
}

export function requireLocal(p: MockProject) {
  if (!p.local) {
    throw new EngineError(
      "not-downloaded",
      "This project isn’t on this computer. Download it first.",
    );
  }
  return p.local;
}

function statusOf(p: MockProject): ProjectStatus {
  if (latestVersion(p).deleted) return "in-trash";
  if (!p.local) return "not-downloaded";
  if (p.folderMissing) return "folder-missing";
  if (p.returned) return "folder-returned";
  const changed = diff(versionFiles(p, p.local.base), p.local.files).length > 0;
  const behind = p.local.base < latestVersion(p).number;
  if (changed && behind) return "local-changes-and-update";
  if (changed) return "local-changes";
  if (behind) return "update-available";
  return "up-to-date";
}

export function projectSummary(register: MockRegister, p: MockProject): ProjectSummary {
  const latest = latestVersion(p);
  const status = statusOf(p);
  const changes =
    p.local && !p.folderMissing && !p.returned
      ? diff(versionFiles(p, p.local.base), p.local.files)
      : [];
  return {
    id: p.id,
    name: p.name,
    status,
    latest: versionInfo(p, latest),
    localVersion: p.local?.base ?? null,
    localChanges: changes.length > 0 ? counts(changes) : null,
    trashedAt: latest.deleted ? latest.createdAt : null,
    erasedOn: latest.deleted ? erasedOn(latest) : null,
    folder: p.local ? `${register.info.folder}/${p.folderName ?? p.name}` : null,
    link: null,
    existingFolder: !p.local && !latest.deleted && (p.existing?.size ?? 0) > 0,
    activity: p.activity,
  };
}

export function addingProject(register: MockRegister, adding: MockAdding): AddingProject {
  return {
    id: adding.id,
    name: adding.folder.name,
    folder: `${register.info.folder}/${adding.folder.name}`,
    message: adding.message,
  };
}

export function versionInfo(p: MockProject, v: VersionRecord): VersionInfo {
  return {
    number: v.number,
    author: v.author,
    createdAt: v.createdAt,
    publishedAt: v.createdAt,
    message: v.message,
    restoredFrom: v.restoredFrom ?? null,
    deleted: v.deleted,
    changes: counts(diff(versionFiles(p, v.number - 1), v.files)),
    sizeBytes: [...v.files.values()].reduce((total, f) => total + f.size, 0),
  };
}

export function diff(from: Files, to: Files): FileChange[] {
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

export function sum(changes: FileChange[]) {
  return changes.reduce((total, c) => total + c.sizeBytes, 0);
}

function same(a: FileState | undefined, b: FileState | undefined) {
  return a?.content === b?.content;
}

export function liveSets(files: Files): LiveSetInfo[] {
  return [...files.keys()]
    .filter((path) => path.endsWith(".als"))
    .map((path) => ({ path, savedWith: { major: 12, minor: 1, patch: 5 } }));
}

function resolveConflict(
  path: string,
  mineModifiedAt: string | null,
  target: VersionRecord,
  me: Member,
  taken: Set<string>,
  choice: ConflictChoice = "keep-both",
) {
  const mine = mineModifiedAt !== null;
  const theirs = target.files.get(path);
  const conflict: Conflict = {
    path,
    theirs: target.author,
    mineModifiedAt,
    theirsSizeBytes: theirs?.size ?? null,
    choice,
    copy: choice === "keep-both" && mine && theirs ? freeConflictName(path, me.name, taken) : null,
  };
  return {
    conflict,
    take: choice === "take-theirs" || (choice === "keep-both" && theirs !== undefined),
    backup: choice === "take-theirs" && mine,
  };
}

/** The per-path rules for Update in docs/architecture.md. */
export function updatePlan(
  p: MockProject,
  target: number,
  choices: Record<string, ConflictChoice>,
  me: Member,
) {
  const local = requireLocal(p);
  const base = versionFiles(p, local.base);
  const targetVersion = p.versions.find((v) => v.number === target) ?? latestVersion(p);
  const remote = targetVersion.files;
  const result: Files = new Map(local.files);
  const preview: ChangePreview = {
    targetVersion: targetVersion.number,
    changes: [],
    backedUp: [],
    keptLocal: [],
    conflicts: [],
    downloadBytes: 0,
    publishes: false,
  };
  const paths = new Set([...base.keys(), ...local.files.keys(), ...remote.keys()]);
  const taken = new Set([...paths].map((path) => path.toLowerCase()));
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
      const { conflict, take, backup } = resolveConflict(
        path,
        l ? minutesAgo(35) : null,
        targetVersion,
        me,
        taken,
        choices[path],
      );
      preview.conflicts.push(conflict);
      if (conflict.copy && l) result.set(conflict.copy, l);
      if (backup) preview.backedUp.push(path);
      if (take) applyRemote(path, l, r, result, preview);
    }
  }
  return { preview, result };
}

function startFolderComparison(p: MockProject, existing: Files, folder: string | null) {
  const returned = Boolean((p.returned || folder !== null) && p.local);
  const target =
    (returned && p.versions.find((v) => v.number === p.local?.base)) || latestVersion(p);
  const here = new Set([...existing.values()].map((f) => f.content));
  const local = [...existing].sort();
  const comparison: FolderComparison = {
    targetVersion: target.number,
    folder: folder ?? p.folderName ?? p.name,
    folderReturned: returned,
    reconnected: false,
    same: [],
    onlyShared: [],
    onlyHere: local
      .filter(([path]) => !target.files.has(path))
      .map(([path, file]) => ({ path, sizeBytes: file.size })),
    conflicts: [],
    downloadBytes: 0,
    inCommon: [...target.files].some(
      ([path, file]) => here.has(file.content) || (returned && existing.has(path)),
    ),
    profile: [...target.files.keys()].some((path) => path.endsWith(".als"))
      ? "ableton-live"
      : "generic",
    shown: JSON.stringify(local.map(([path, file]) => [path, file.content])),
  };
  return { comparison, target, here };
}

/** The folder `existing` read as the latest version plus the person's own changes; a folder
 * that came back is read against the version this computer had. */
export function folderPlan(
  p: MockProject,
  existing: Files,
  choices: Record<string, ConflictChoice>,
  absent: AbsentFiles | null,
  folder: string | null,
  me: Member,
) {
  const { comparison, target, here } = startFolderComparison(p, existing, folder);
  const returned = comparison.folderReturned;
  const result: Files = new Map(existing);
  const written: FileChange[] = [];
  const backedUp: string[] = [];
  const taken = new Set([...existing.keys(), ...target.files.keys()].map((p) => p.toLowerCase()));
  for (const [path, theirs] of [...target.files].sort()) {
    const mine = existing.get(path);
    const file = { path, sizeBytes: theirs.size };
    if (same(mine, theirs)) {
      comparison.same.push(file);
      continue;
    }
    if (!mine) {
      comparison.onlyShared.push(file);
      if (returned && absent === "keep-removed") continue;
    } else {
      const { conflict, take, backup } = resolveConflict(
        path,
        daysAgo(4),
        target,
        me,
        taken,
        choices[path],
      );
      comparison.conflicts.push(conflict);
      if (conflict.copy) result.set(conflict.copy, mine);
      if (backup) backedUp.push(path);
      if (!take) continue;
    }
    result.set(path, theirs);
    written.push({ ...file, kind: mine ? "changed" : "added" });
    if (!here.has(theirs.content)) comparison.downloadBytes += theirs.size;
  }
  return { comparison, result, written, backedUp };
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

/** The next numbered `name (conflict, member, date[, n]).ext` no path in `taken` (lower case)
 * uses, as the engine picks it; the name is then taken too. */
function freeConflictName(path: string, member: string, taken: Set<string>) {
  const dot = path.lastIndexOf(".");
  const date = new Date().toISOString().slice(0, 10);
  for (let n = 1; ; n++) {
    const suffix = ` (conflict, ${member}, ${date}${n > 1 ? `, ${n}` : ""})`;
    const name =
      dot > path.lastIndexOf("/") + 1
        ? path.slice(0, dot) + suffix + path.slice(dot)
        : path + suffix;
    if (!taken.has(name.toLowerCase())) {
      taken.add(name.toLowerCase());
      return name;
    }
  }
}

export function restorePreview(p: MockProject, number: number): ChangePreview {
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
    publishes: diff(latestVersion(p).files, target).length > 0 || latestVersion(p).deleted,
  };
}

const NOT_PORTABLE = /[<>:"\\|?*]|[. ]$/;

export function problems(files: Files): FileProblem[] {
  const found: FileProblem[] = [];
  const byLowercase = new Map<string, string>();
  for (const [path, f] of [...files].sort(([a], [b]) => a.localeCompare(b))) {
    if (f.problem) found.push({ path, reason: f.problem, otherPath: null });
    if (path.split("/").some((part) => NOT_PORTABLE.test(part))) {
      found.push({ path, reason: "name-not-portable", otherPath: null });
    }
    const other = byLowercase.get(path.toLowerCase());
    if (other) found.push({ path, reason: "differs-only-by-case", otherPath: other });
    byLowercase.set(path.toLowerCase(), path);
  }
  return found;
}
