import { useState } from "react";

/** A form that sends one engine call at a time. After a success `working` stays set, as the
 * form usually makes way for what comes next; `idle` clears it for a form that stays. */
export function useSubmit() {
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<unknown>(null);

  function submit<T>(call: () => Promise<T>, then: (result: T) => void, { idle = false } = {}) {
    setWorking(true);
    setError(null);
    call().then(
      (result) => {
        if (idle) setWorking(false);
        then(result);
      },
      (caught: unknown) => {
        setError(caught);
        setWorking(false);
      },
    );
  }

  return { working, error, setError, submit };
}
