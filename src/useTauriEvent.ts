import { listen } from '@tauri-apps/api/event';
import { useEffect, useRef, useState } from 'react';

/**
 * Calls `onEvent` with the payload of every `event` (a name from src-tauri/src/app/events.rs)
 * while the component is mounted, and unlistens when it unmounts. `onEvent` may change between
 * renders without listening again.
 */
export const useTauriEvent = <T>(event: string, onEvent: (payload: T) => void) => {
  const handler = useRef(onEvent);
  useEffect(() => {
    handler.current = onEvent;
  });

  useEffect(() => {
    const unlisten = listen<T>(event, (e) => handler.current(e.payload));
    return () => {
      unlisten.then((f) => f());
    };
  }, [event]);
};

/**
 * The latest payload of `event`, null before the first one.
 */
export const useLatestEvent = <T>(event: string): T | null => {
  const [latest, setLatest] = useState<T | null>(null);
  useTauriEvent<T>(event, (payload) => setLatest(payload));
  return latest;
};
