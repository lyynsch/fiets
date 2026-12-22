import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect } from 'react';
import { showError } from '@/errors';
import { useStoredState } from '@/useStoredState';
import { WorkoutProgress } from '../workoutProgress.models';
import { CurrentInterval, DEFAULT_ERG_OFF_RESISTANCE, isResistance } from './ride.models';

/**
 * ERG off and on for the current interval; the next one has it on again. Off, the trainer
 * holds the resistance the rider last rode with ERG off, also in an earlier ride. `toggle` is
 * null in an interval without a power target, where there is no ERG.
 */
export const useErgToggle = (progress: WorkoutProgress, interval: CurrentInterval | null) => {
  const [stored, setStored] = useStoredState<string>(
    'fiets.ride.ergOffResistance',
    `${DEFAULT_ERG_OFF_RESISTANCE}`,
    isResistance
  );
  const off = progress.ergOff !== null;

  // With the interval's offset, so the level found by tapping is the one next time.
  const ridden = off && progress.targetResistance !== null ? `${progress.targetResistance}` : null;
  useEffect(() => {
    if (ridden !== null && ridden !== stored) {
      setStored(ridden);
    }
  });

  const stepStartMs = interval && !interval.shape.free ? interval.shape.startMs : null;
  const toggle = useCallback(() => {
    if (stepStartMs !== null) {
      invoke('set_workout_erg_off', {
        stepStartMs,
        resistance: off ? null : Number(stored),
      }).catch((e) => showError(`Failed to turn ERG ${off ? 'on' : 'off'}`, e));
    }
  }, [stepStartMs, off, stored]);

  return { on: stepStartMs !== null && !off, toggle: stepStartMs !== null ? toggle : null };
};
