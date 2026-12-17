import { useCallback, useEffect, useRef, useState } from "react";
import { useEngine } from "../engine/context";

export function useSetupAttempt<T extends { attemptId: number }>() {
  const engine = useEngine();
  const active = useRef<{ id?: number } | null>(null);
  const [checked, setChecked] = useState<T | null>(null);

  const forget = useCallback(() => {
    const id = active.current?.id;
    active.current = null;
    if (id !== undefined) void engine.forgetSetupCode(id);
  }, [engine]);

  useEffect(() => forget, [forget]);

  const check = useCallback(
    async (start: () => Promise<T>) => {
      const attempt: { id?: number } = {};
      active.current = attempt;
      const result = await start();
      if (active.current !== attempt) {
        void engine.forgetSetupCode(result.attemptId);
        return null;
      }
      attempt.id = result.attemptId;
      setChecked(result);
      return result;
    },
    [engine],
  );

  function discard() {
    forget();
    setChecked(null);
  }

  function finish(id: number) {
    if (active.current?.id !== id) return false;
    active.current = null;
    return true;
  }

  return { check, checked, discard, finish };
}
