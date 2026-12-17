import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import type { RegisterId } from "./registerTypes";
import type { AppInfo, Engine, EngineEvent } from "./types";

const EngineContext = createContext<{ engine: Engine; app: AppInfo } | null>(null);

export function EngineProvider({
  engine,
  app = {
    trial: false,
    version: "0.1.0",
    checksForUpdates: false,
    savesPrivateFiles: true,
    computerName: null,
  },
  children,
}: {
  engine: Engine;
  app?: AppInfo;
  children: ReactNode;
}) {
  return <EngineContext value={{ engine, app }}>{children}</EngineContext>;
}

function useEngineContext() {
  const context = useContext(EngineContext);
  if (!context) throw new Error("useEngine needs an EngineProvider");
  return context;
}

export function useEngine(): Engine {
  return useEngineContext().engine;
}

export function useAppInfo(): AppInfo {
  return useEngineContext().app;
}

const SETTLE_MS = 35_000;

export type Live<T> =
  { state: "loading" } | { state: "error"; error: unknown } | { state: "ready"; data: T };

/** Whether `event` can change what is shown about `register`'s projects. */
function changesProjects(event: EngineEvent, register: RegisterId): boolean {
  switch (event.type) {
    case "registers-changed":
      return true;
    case "projects-changed":
      return event.register === register;
    case "activity": {
      if (event.register !== register) return false;
      const update = event.update;
      return (
        update.type === "local-changes" ||
        (update.type === "polled" &&
          update.latestChanged.length +
            update.newerVersions.length +
            update.activityChanged.length >
            0)
      );
    }
    case "notice":
    case "show":
      return false;
  }
}

/** Loads `load()` and loads it again whenever the engine reports a change. With `register`,
 * only changes to that register's projects count. */
export function useLive<T>(
  load: (engine: Engine) => Promise<T>,
  key: string,
  register?: RegisterId,
): Live<T> {
  const engine = useEngine();
  const [result, setResult] = useState<{ key: string; live: Live<T> }>({
    key,
    live: { state: "loading" },
  });
  useEffect(() => {
    let current = true;
    const run = () => {
      load(engine).then(
        (data) => {
          if (current) setResult({ key, live: { state: "ready", data } });
        },
        (error: unknown) => {
          if (current) setResult({ key, live: { state: "error", error } });
        },
      );
    };
    run();
    const timers: ReturnType<typeof setTimeout>[] = [];
    const unsubscribe = engine.subscribe((event) => {
      const relevant =
        register === undefined
          ? event.type === "registers-changed"
          : changesProjects(event, register);
      if (!relevant) return;
      run();
      // The monitor counts files written in the last half minute as changed and reports only
      // when that flips, so an edit made meanwhile shows up only if we look again later.
      if (event.type === "activity" && event.update.type === "local-changes") {
        timers.push(setTimeout(run, SETTLE_MS));
      }
    });
    return () => {
      current = false;
      timers.forEach(clearTimeout);
      unsubscribe();
    };
    // `key` identifies what `load` loads, so a new closure with the same key is not a change.
  }, [engine, key, register]); // eslint-disable-line react-hooks/exhaustive-deps

  return result.key === key ? result.live : { state: "loading" };
}

/** Whether the register's background checks currently fail to reach the online storage. */
export function useUnreachable(register: RegisterId): boolean {
  const engine = useEngine();
  const [unreachable, setUnreachable] = useState(false);
  useEffect(
    () =>
      engine.subscribe((event) => {
        if (event.type !== "activity" || event.register !== register) return;
        if (event.update.type === "failed" && event.update.project === null) setUnreachable(true);
        if (event.update.type === "polled") setUnreachable(false);
      }),
    [engine, register],
  );
  return unreachable;
}
