import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { OnProgress, Progress } from "../engine/types";

export type TaskKind = "download" | "share" | "update" | "restore" | "add" | "other";

export interface RunningTask {
  kind: TaskKind;
  progress?: Progress;
}

export interface Toast {
  id: number;
  message: string;
  tone: "done" | "problem";
}

interface Tasks {
  running: Record<string, RunningTask | undefined>;
  toasts: Toast[];
  /** Runs `op` for `key` (a project id), tracking its progress. Rejections propagate. */
  run<T>(key: string, kind: TaskKind, op: (onProgress: OnProgress) => Promise<T>): Promise<T>;
  notify(message: string, tone?: Toast["tone"]): void;
  dismiss(id: number): void;
}

const TasksContext = createContext<Tasks | null>(null);

export function TasksProvider({ children }: { children: ReactNode }) {
  const [running, setRunning] = useState<Record<string, RunningTask | undefined>>({});
  const [toasts, setToasts] = useState<Toast[]>([]);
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

  const run = useCallback(
    async <T,>(key: string, kind: TaskKind, op: (onProgress: OnProgress) => Promise<T>) => {
      setRunning((all) => ({ ...all, [key]: { kind } }));
      try {
        return await op((progress) => {
          setRunning((all) => ({ ...all, [key]: { kind, progress } }));
        });
      } finally {
        setRunning((all) => ({ ...all, [key]: undefined }));
      }
    },
    [],
  );

  const value = useMemo(
    () => ({ running, toasts, run, notify, dismiss }),
    [running, toasts, run, notify, dismiss],
  );
  return <TasksContext value={value}>{children}</TasksContext>;
}

export function useTasks(): Tasks {
  const tasks = useContext(TasksContext);
  if (!tasks) throw new Error("useTasks needs a TasksProvider");
  return tasks;
}
