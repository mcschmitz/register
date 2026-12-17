import { useEffect, useRef, useState } from "react";
import { useTasks, type TaskKind } from "../app/tasks";
import type { OnProgress } from "../engine/projectTypes";

/** Runs an engine operation from a dialog. The operation keeps going if the dialog closes;
 * its outcome then arrives as a notification instead. */
export function useOperation(key: string, kind: TaskKind) {
  const tasks = useTasks();
  const open = useRef(true);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
    };
  }, []);

  return {
    running: tasks.running[key],
    error,
    start<T>(
      op: (onProgress: OnProgress) => Promise<T>,
      done: { message: (result: T) => string; then: (result: T) => void },
      failed: (error: unknown) => string,
    ) {
      setError(null);
      tasks.run(key, kind, op).then(
        (result) => {
          tasks.notify(done.message(result));
          if (open.current) done.then(result);
        },
        (caught: unknown) => {
          if (open.current) setError(caught);
          else tasks.notify(failed(caught), "problem");
        },
      );
    },
  };
}
