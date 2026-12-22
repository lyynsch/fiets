import { useCallback, useEffect, useRef, useState } from 'react';
import { showError } from '@/errors';
import { createLatestSender, LatestSender } from './latestSender';

/** How long a tapped value is shown after it was sent, at most, if the backend never tells it */
const SHOWN_AFTER_SENT_MS = 2_000;

/** How a value gets to the backend. Defined once, outside the component. */
export interface TappedValueChannel<T> {
  send: (value: T) => Promise<void>;
  /** What the rider reads when sending fails */
  failure: string;
  same: (a: T, b: T) => boolean;
}

/**
 * A value of the running workout the rider changes by tapping: a tap shows at once and reaches
 * the backend through a `LatestSender`. The tapped value is shown until the backend's progress
 * tells the same (or a send fails), so the number doesn't jump back meanwhile. `backendValue`
 * keeps its identity while it is the same.
 */
export const useTappedValue = <T>(backendValue: T, channel: TappedValueChannel<T>) => {
  const [tapped, setTapped] = useState<{ value: T } | null>(null);
  const [pending, setPending] = useState(false);
  const sender = useRef<LatestSender<T> | null>(null);

  useEffect(() => {
    const created = createLatestSender<T>({
      send: channel.send,
      onError: (e) => {
        setTapped(null);
        showError(channel.failure, e);
      },
      onPendingChange: setPending,
    });
    sender.current = created;
    return () => created.dispose();
  }, [channel]);

  // Sent, and told back by the backend: its value counts again.
  useEffect(() => {
    if (pending || tapped === null) {
      return;
    }
    if (channel.same(tapped.value, backendValue)) {
      setTapped(null);
      return;
    }
    const timeout = setTimeout(() => setTapped(null), SHOWN_AFTER_SENT_MS);
    return () => clearTimeout(timeout);
  }, [pending, tapped, backendValue, channel]);

  const tap = useCallback((value: T) => {
    setTapped({ value });
    sender.current?.set(value);
  }, []);

  return { value: tapped ? tapped.value : backendValue, tap };
};
