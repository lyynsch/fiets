import { invoke } from '@tauri-apps/api/core';
import { useMemo } from 'react';
import { showError } from '@/errors';
import { WorkoutProgress } from '../workoutProgress.models';
import { CurrentInterval, EXTEND_MS } from './ride.models';

/**
 * What the rider does with the current interval's time: skip the rest of it, ride it
 * `EXTEND_MS` longer, hold it until they let it go, or ride it once more. Each names the
 * interval it is for, so one sent late doesn't hit the next. Null where there is nothing to do.
 */
export const useIntervalCommands = (
  progress: WorkoutProgress,
  interval: CurrentInterval | null
) => {
  const stepStartMs = interval?.shape.startMs ?? null;
  // The last interval isn't skipped: that would end the workout, which only Stop does.
  const canSkip = interval !== null && interval.next !== null;
  const { held } = progress;

  return useMemo(() => {
    const command = (name: string, failure: string, args: Record<string, unknown> = {}) =>
      stepStartMs === null
        ? null
        : () => {
            invoke(name, { stepStartMs, ...args }).catch((e) => showError(failure, e));
          };
    return {
      skip: canSkip ? command('skip_workout_step', 'Failed to skip the interval') : null,
      extend: command('extend_workout_step', 'Failed to extend the interval', { byMs: EXTEND_MS }),
      toggleHold: command(
        'set_workout_step_held',
        held ? 'Failed to let the interval go on' : 'Failed to hold the interval',
        { held: !held }
      ),
      repeat: command('repeat_workout_step', 'Failed to repeat the interval'),
    };
  }, [stepStartMs, canSkip, held]);
};
