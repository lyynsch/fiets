import { invoke } from '@tauri-apps/api/core';
import { useMemo } from 'react';
import { WorkoutProgress } from '../workoutProgress.models';
import { CurrentInterval, offsetUnit, riddenShape, stepOffset } from './ride.models';
import { TappedValueChannel, useTappedValue } from './useTappedValue';

/**
 * The offset for the interval that starts at `startMs`, so one sent late doesn't change the
 * next, and for its power or its resistance, so W don't become % when ERG goes off meanwhile
 */
interface IntervalOffset {
  startMs: number | null;
  unit: 'W' | '%';
  offset: number;
}

const OFFSET: TappedValueChannel<IntervalOffset> = {
  send: ({ startMs, unit, offset }) =>
    invoke<void>('set_workout_step_offset', {
      stepStartMs: startMs,
      offset: { kind: unit === 'W' ? 'power' : 'resistance', value: offset },
    }),
  failure: 'Failed to change the interval',
  same: (a, b) => a.startMs === b.startMs && a.unit === b.unit && a.offset === b.offset,
};

/**
 * Added to the current interval's target only, in steps of 5: W, or percentage points of a
 * resistance (`unit`). Back to 0 with the next interval, also when the last tap wasn't sent
 * yet.
 */
export const useIntervalOffset = (progress: WorkoutProgress, interval: CurrentInterval | null) => {
  const startMs = interval?.shape.startMs ?? null;
  const shape = interval ? riddenShape(interval.shape, progress.ergOff) : null;
  const unit = offsetUnit(shape);
  const backendValue = progress.stepOffset;
  const backendOffset = useMemo(
    () => ({ startMs, unit, offset: backendValue }),
    [startMs, unit, backendValue]
  );
  const { value, tap } = useTappedValue(backendOffset, OFFSET);
  const offset = value.startMs === startMs && value.unit === unit ? value.offset : backendValue;

  const after = (steps: number) =>
    shape ? stepOffset(offset, steps, shape, progress.ftp, progress.intensity) : offset;
  const step = (steps: number) => {
    const next = after(steps);
    if (next !== offset) {
      tap({ startMs, unit, offset: next });
    }
  };

  return { offset, unit, step, canEase: after(-1) !== offset, canHarden: after(1) !== offset };
};
