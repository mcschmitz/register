import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type {
  FolderComparison,
  OnProgress,
  Progress,
  ProjectSummary,
} from "../engine/projectTypes";
import type { RegisterId } from "../engine/registerTypes";
import { recent, secondsLeft, type Sample } from "./timeLeft";

export type TaskKind =
  "download" | "compare" | "use-folder" | "share" | "update" | "restore" | "add" | "other";

export interface RunningTask {
  kind: TaskKind;
  progress?: Progress;
  /** Once the speed is steady enough to tell. */
  secondsLeft?: number;
}

/** An operation that failed after its dialog closed; shown where the project is. */
export interface FailedTask {
  kind: TaskKind;
  error: unknown;
  /** Absent when trying the same again cannot help. */
  retry?: () => void;
}

interface Toast {
  id: number;
  message: string;
  tone: "done" | "problem";
}

interface Outcome<T> {
  /** Told in a toast; nothing is told for an empty text. */
  done: (result: T) => string;
  failed: (error: unknown) => string;
  /** Whether trying again can help; by default it can. */
  retryable?: (error: unknown) => boolean;
  /** Errors that are not failures, such as the person cancelling. */
  ignore?: (error: unknown) => boolean;
  then?: (result: T) => void;
}

/** A finished comparison waiting to be shown. */
interface HeldComparison {
  project: ProjectSummary;
  comparison: FolderComparison;
}

interface Tasks {
  running: Record<string, RunningTask | undefined>;
  failed: Record<string, FailedTask | undefined>;
  toasts: Toast[];
  /** Runs `op` for `key` (a project id), tracking its progress. Rejections propagate. */
  run<T>(key: string, kind: TaskKind, op: (onProgress: OnProgress) => Promise<T>): Promise<T>;
  /** Runs `op` in the background: the outcome is told in a toast, and a failure stays with
   * `key` until it is tried again or dismissed. */
  start<T>(
    key: string,
    kind: TaskKind,
    op: (onProgress: OnProgress) => Promise<T>,
    outcome: Outcome<T>,
  ): void;
  dismissFailure(key: string): void;
  /** Finished comparisons by register, oldest first. They outlive the screen that started them. */
  comparisons: Record<RegisterId, HeldComparison[] | undefined>;
  holdComparison(register: RegisterId, held: HeldComparison): void;
  /** Lets go of the oldest one. */
  dropComparison(register: RegisterId): void;
  notify(message: string, tone?: Toast["tone"]): void;
  dismiss(id: number): void;
}

const TasksContext = createContext<Tasks | null>(null);

const transferring = new Set<Progress["phase"]>(["reading", "uploading", "downloading"]);

export function TasksProvider({ children }: { children: ReactNode }) {
  const [running, setRunning] = useState<Record<string, RunningTask | undefined>>({});
  const [failed, setFailed] = useState<Record<string, FailedTask | undefined>>({});
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [comparisons, setComparisons] = useState<Record<RegisterId, HeldComparison[] | undefined>>(
    {},
  );
  const nextToast = useRef(1);

  const dismiss = useCallback((id: number) => {
    setToasts((all) => all.filter((t) => t.id !== id));
  }, []);

  const notify = useCallback(
    (message: string, tone: Toast["tone"] = "done") => {
      const id = nextToast.current++;
      setToasts((all) => [...all.slice(-2), { id, message, tone }]);
      setTimeout(() => {
        dismiss(id);
      }, 6000);
    },
    [dismiss],
  );

  const holdComparison = useCallback((register: RegisterId, held: HeldComparison) => {
    setComparisons((all) => ({ ...all, [register]: [...(all[register] ?? []), held] }));
  }, []);

  const dropComparison = useCallback((register: RegisterId) => {
    setComparisons((all) => ({ ...all, [register]: all[register]?.slice(1) }));
  }, []);

  const dismissFailure = useCallback((key: string) => {
    setFailed((all) => ({ ...all, [key]: undefined }));
  }, []);

  const run = useCallback(
    async <T,>(key: string, kind: TaskKind, op: (onProgress: OnProgress) => Promise<T>) => {
      setFailed((all) => ({ ...all, [key]: undefined }));
      setRunning((all) => ({ ...all, [key]: { kind } }));
      let startedAt: number | undefined;
      let samples: Sample[] = [];
      try {
        return await op((progress) => {
          let left: number | undefined;
          if (transferring.has(progress.phase)) {
            const now = Date.now();
            startedAt ??= now;
            samples = [...recent(samples, now), { at: now, doneBytes: progress.doneBytes }];
            left = secondsLeft(startedAt, samples, progress.totalBytes);
          }
          setRunning((all) => ({ ...all, [key]: { kind, progress, secondsLeft: left } }));
        });
      } finally {
        setRunning((all) => ({ ...all, [key]: undefined }));
      }
    },
    [],
  );

  const start = useCallback(
    <T,>(
      key: string,
      kind: TaskKind,
      op: (onProgress: OnProgress) => Promise<T>,
      outcome: Outcome<T>,
    ) => {
      const attempt = () => {
        run(key, kind, op).then(
          (result) => {
            const message = outcome.done(result);
            if (message) notify(message);
            outcome.then?.(result);
          },
          (error: unknown) => {
            if (outcome.ignore?.(error)) return;
            notify(outcome.failed(error), "problem");
            const retryable = outcome.retryable?.(error) ?? true;
            setFailed((all) => ({
              ...all,
              [key]: { kind, error, retry: retryable ? attempt : undefined },
            }));
          },
        );
      };
      attempt();
    },
    [run, notify],
  );

  const value = useMemo(
    () => ({
      running,
      failed,
      toasts,
      comparisons,
      run,
      start,
      dismissFailure,
      holdComparison,
      dropComparison,
      notify,
      dismiss,
    }),
    [
      running,
      failed,
      toasts,
      comparisons,
      run,
      start,
      dismissFailure,
      holdComparison,
      dropComparison,
      notify,
      dismiss,
    ],
  );
  return <TasksContext value={value}>{children}</TasksContext>;
}

export function useTasks(): Tasks {
  const tasks = useContext(TasksContext);
  if (!tasks) throw new Error("useTasks needs a TasksProvider");
  return tasks;
}
