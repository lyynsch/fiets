import { useState } from 'react';

/**
 * State kept in `localStorage` under `key`, so it survives restarts. A missing or invalid stored
 * value gives `initial`. Storage may be unavailable; the state then works for the session only.
 */
export const useStoredState = <T extends string>(
  key: string,
  initial: T,
  isValid: (value: string) => value is T
) => {
  const [value, setValue] = useState<T>(() => {
    try {
      const stored = localStorage.getItem(key);
      return stored !== null && isValid(stored) ? stored : initial;
    } catch {
      return initial;
    }
  });

  const set = (next: T) => {
    setValue(next);
    try {
      localStorage.setItem(key, next);
    } catch {
      // Not remembered, but still set.
    }
  };

  return [value, set] as const;
};
