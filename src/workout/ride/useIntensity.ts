import { invoke } from '@tauri-apps/api/core';
import { useCallback } from 'react';
import { WorkoutProgress } from '../workoutProgress.models';
import { stepPercent } from './ride.models';
import { TappedValueChannel, useTappedValue } from './useTappedValue';

const PERCENT: TappedValueChannel<number> = {
  send: (percent) =>
    invoke<void>('set_workout_intensity', { intensity: { kind: 'percent', value: percent } }),
  failure: 'Failed to change the intensity',
  same: (a, b) => a === b,
};

/** The running workout's intensity as a percentage, and steps of 1 % */
export const useIntensity = (progress: WorkoutProgress) => {
  const { value: percent, tap } = useTappedValue(
    stepPercent(progress.intensity, 0, progress.ftp),
    PERCENT
  );

  const step = useCallback(
    (steps: number) => {
      const next = stepPercent({ kind: 'percent', value: percent }, steps, progress.ftp);
      if (next !== percent) {
        tap(next);
      }
    },
    [percent, progress.ftp, tap]
  );

  const reset = useCallback(() => step(100 - percent), [step, percent]);

  return { percent, step, reset };
};
