import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useRef, useState } from 'react';
import { showError } from '@/errors';
import { WorkoutProgress } from '../workoutProgress.models';
import { createIntensitySender, IntensitySender } from './intensitySender';
import { stepPercent } from './ride.models';

/** How long a tapped value is shown after it was sent, at most, if the backend never tells it */
const SHOWN_AFTER_SENT_MS = 2_000;

/**
 * The running workout's intensity as a percentage, and steps of 1 % that show at once and reach
 * the backend through an `IntensitySender`. The tapped value is shown until the backend's
 * progress tells the same (or a send fails), so the number doesn't jump back meanwhile.
 */
export const useIntensity = (progress: WorkoutProgress) => {
  const backendPercent = stepPercent(progress.intensity, 0, progress.ftp);
  const [tapped, setTapped] = useState<number | null>(null);
  const [pending, setPending] = useState(false);
  const sender = useRef<IntensitySender | null>(null);

  useEffect(() => {
    const created = createIntensitySender({
      send: (percent) =>
        invoke<void>('set_workout_intensity', { intensity: { kind: 'percent', value: percent } }),
      onError: (e) => {
        setTapped(null);
        showError('Failed to change the intensity', e);
      },
      onPendingChange: setPending,
    });
    sender.current = created;
    return () => created.dispose();
  }, []);

  // Sent, and told back by the backend: its value counts again.
  useEffect(() => {
    if (pending || tapped === null) {
      return;
    }
    if (tapped === backendPercent) {
      setTapped(null);
      return;
    }
    const timeout = setTimeout(() => setTapped(null), SHOWN_AFTER_SENT_MS);
    return () => clearTimeout(timeout);
  }, [pending, tapped, backendPercent]);

  const percent = tapped ?? backendPercent;

  const step = useCallback(
    (steps: number) => {
      const next = stepPercent({ kind: 'percent', value: percent }, steps, progress.ftp);
      if (next !== percent) {
        setTapped(next);
        sender.current?.set(next);
      }
    },
    [percent, progress.ftp]
  );

  const reset = useCallback(() => step(100 - percent), [step, percent]);

  return { percent, step, reset };
};
