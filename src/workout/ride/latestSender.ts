/**
 * Sends the latest value a rider taps (the intensity, an interval's offset) to the backend without sending each tap: a value goes
 * once there was no tap for `quietMs`, and at least every `maxWaitMs` while the taps go on.
 * One request at a time; a value set meanwhile is sent after it, only the latest. Tested with
 * fake timers (latestSender.test.ts); `useTappedValue` uses it from React.
 */

export interface LatestSenderOptions<T> {
  /** Sends a value; the promise settles when the backend has answered */
  send: (value: T) => Promise<void>;
  /** Called when a send fails, after which the backend's value counts again */
  onError: (error: unknown) => void;
  /** Called with `true` while a value waits or is sent, `false` once everything is sent */
  onPendingChange: (pending: boolean) => void;
  quietMs?: number;
  maxWaitMs?: number;
}

export interface LatestSender<T> {
  /** The value to send next; replaces one still waiting */
  set: (value: T) => void;
  /** Drops what waits and stops the timers; a request in flight still finishes */
  dispose: () => void;
}

export const QUIET_MS = 400;
export const MAX_WAIT_MS = 1_000;

export const createLatestSender = <T>({
  send,
  onError,
  onPendingChange,
  quietMs = QUIET_MS,
  maxWaitMs = MAX_WAIT_MS,
}: LatestSenderOptions<T>): LatestSender<T> => {
  let waiting: { value: T } | null = null;
  let inFlight = false;
  let quietTimer: ReturnType<typeof setTimeout> | null = null;
  let maxWaitTimer: ReturnType<typeof setTimeout> | null = null;
  let disposed = false;
  let pending = false;

  const setPending = (next: boolean) => {
    if (next !== pending) {
      pending = next;
      onPendingChange(next);
    }
  };

  const clearTimers = () => {
    if (quietTimer !== null) clearTimeout(quietTimer);
    if (maxWaitTimer !== null) clearTimeout(maxWaitTimer);
    quietTimer = null;
    maxWaitTimer = null;
  };

  const flush = () => {
    clearTimers();
    if (inFlight || waiting === null || disposed) {
      return;
    }
    const { value } = waiting;
    waiting = null;
    inFlight = true;
    send(value)
      .catch((e: unknown) => {
        if (!disposed) onError(e);
      })
      .finally(() => {
        inFlight = false;
        if (disposed) return;
        if (waiting !== null) {
          // Set while this one was out: it has waited long enough.
          flush();
        } else {
          setPending(false);
        }
      });
  };

  return {
    set: (value) => {
      if (disposed) return;
      waiting = { value };
      setPending(true);
      if (quietTimer !== null) clearTimeout(quietTimer);
      quietTimer = setTimeout(flush, quietMs);
      if (maxWaitTimer === null) {
        maxWaitTimer = setTimeout(flush, maxWaitMs);
      }
    },
    dispose: () => {
      disposed = true;
      waiting = null;
      clearTimers();
    },
  };
};
