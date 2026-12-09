import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import type { Engine } from "./types";

const EngineContext = createContext<Engine | null>(null);

export function EngineProvider({ engine, children }: { engine: Engine; children: ReactNode }) {
  return <EngineContext value={engine}>{children}</EngineContext>;
}

export function useEngine(): Engine {
  const engine = useContext(EngineContext);
  if (!engine) throw new Error("useEngine needs an EngineProvider");
  return engine;
}

export type Live<T> =
  { state: "loading" } | { state: "error"; error: unknown } | { state: "ready"; data: T };

/** Loads `load()` and loads it again whenever the engine reports a change. */
export function useLive<T>(load: (engine: Engine) => Promise<T>, key: string): Live<T> {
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
    const unsubscribe = engine.subscribe(run);
    return () => {
      current = false;
      unsubscribe();
    };
    // `key` identifies what `load` loads, so a new closure with the same key is not a change.
  }, [engine, key]); // eslint-disable-line react-hooks/exhaustive-deps

  return result.key === key ? result.live : { state: "loading" };
}
