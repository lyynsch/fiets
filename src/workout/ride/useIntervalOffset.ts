import { invoke } from '@tauri-apps/api/core';
import { useMemo } from 'react';
import { WorkoutProgress } from '../workoutProgress.models';
import { CurrentInterval, stepOffset } from './ride.models';
import { TappedValueChannel, useTappedValue } from './useTappedValue';

/** W for the interval that starts at `startMs`, so one sent late doesn't change the next */
interface IntervalOffset {
  startMs: number | null;
  watts: number;
}

const OFFSET: TappedValueChannel<IntervalOffset> = {
  send: ({ startMs, watts }) =>
    invoke<void>('set_workout_step_offset', { stepStartMs: startMs, watts }),
  failure: 'Failed to change the interval',
  same: (a, b) => a.startMs === b.startMs && a.watts === b.watts,
};

/**
 * W added to the current interval's targets only, and steps of 5 W. Back to 0 with the next
 * interval, also when the last tap wasn't sent yet.
 */
export const useIntervalOffset = (progress: WorkoutProgress, interval: CurrentInterval | null) => {
  const startMs = interval?.shape.startMs ?? null;
  const backendWatts = progress.stepOffset;
  const backendOffset = useMemo(() => ({ startMs, watts: backendWatts }), [startMs, backendWatts]);
  const { value, tap } = useTappedValue(backendOffset, OFFSET);
  const watts = value.startMs === startMs ? value.watts : backendWatts;

  const after = (steps: number) =>
    interval
      ? stepOffset(watts, steps, interval.shape, progress.ftp, progress.intensity)
      : watts;
  const step = (steps: number) => {
    const next = after(steps);
    if (next !== watts) {
      tap({ startMs, watts: next });
    }
  };

  return { watts, step, canEase: after(-1) !== watts, canHarden: after(1) !== watts };
};
