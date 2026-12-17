import type { Member, OwnerDevice } from "../memberTypes";
import type {
  Activity,
  BackupInfo,
  NewFolder,
  StagedContent,
  UnreadableProject,
  Warning,
} from "../projectTypes";
import type { RegisterInfo } from "../registerTypes";

export interface FileState {
  size: number;
  /** Stands in for the content hash. */
  content: string;
  problem?: "link" | "unreadable" | "still-being-saved";
}

export type Files = Map<string, FileState>;

export interface VersionRecord {
  number: number;
  author: Member;
  createdAt: string;
  message: string;
  restoredFrom?: number;
  deleted: boolean;
  /** On a trash marker: the register's setting when it was moved; absent means 30 days. */
  trashDays?: number | null;
  files: Files;
}

export interface MockProject {
  id: string;
  name: string;
  versions: VersionRecord[];
  local: { base: number; files: Files } | null;
  /** The local folder was renamed, moved or deleted; `local` is what it last held. */
  folderMissing?: boolean;
  /** After it was missing, a folder is at its name again holding these files, which differ
   * from `local`. Nothing uses it until it's compared. */
  returned?: Files;
  /** The project's folder on this computer when it isn't named like the project. */
  folderName?: string;
  activity: Activity[];
  /** The next share loses the race against another member. */
  loseNextShareTo?: Member;
  /** Versions this app cannot read. */
  unreadable?: number[];
  /** What the project's profile says before sharing. */
  warnings?: Warning[];
  /** A folder of the project's name that is here while the project is not downloaded. */
  existing?: Files;
}

type MockFolder = Omit<NewFolder, "missingProject" | "missingProjectId"> & {
  files: Files;
  warnings?: Warning[];
  /** The first attempt to share it loses the connection part way. */
  dropsConnection?: boolean;
};

export interface MockAdding {
  id: string;
  message: string;
  folder: MockFolder;
  /** Bytes an earlier attempt already stored; they are not sent again. */
  stored: number;
  cancelled: boolean;
}

export interface MockRegister {
  info: RegisterInfo;
  projects: MockProject[];
  unreadable: UnreadableProject[];
  newFolders: MockFolder[];
  adding: MockAdding[];
  backups: BackupInfo[];
  staged: StagedContent[];
  /** Everyone with access except the owner. */
  members: Member[];
  /** Null keeps projects in the trash until the owner erases them. */
  trashDays: number | null;
  /** The owner's computers, where the storage lists them. */
  ownerDevices?: OwnerDevice[];
}

export function now() {
  return new Date().toISOString();
}

export function minutesAgo(minutes: number) {
  return new Date(Date.now() - minutes * 60_000).toISOString();
}

export function hoursAgo(hours: number) {
  return minutesAgo(hours * 60);
}

export function daysAgo(days: number) {
  return hoursAgo(days * 24);
}

export function file(size: number, content: string): FileState {
  return { size, content };
}

export function version(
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
