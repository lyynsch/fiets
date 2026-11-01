import { formatDuration } from '@/calendar/calendar.models';
import {
  WorkoutBlock,
  isFreeRideBlock,
  isIntervalBlock,
  isRampBlock,
  isSteadyStateBlock,
} from './workoutBlocks.models';

/**
 * One stretch of the profile: `from` to `to` (fractions of FTP) over `durationMs`, from
 * `startMs`. A free ride has no target and is drawn at `FREE_RIDE_LEVEL`.
 */
export interface ProfileShape {
  startMs: number;
  durationMs: number;
  from: number;
  to: number;
  free: boolean;
}

/** Where a free ride is drawn, as a fraction of FTP */
export const FREE_RIDE_LEVEL = 0.5;

/** The blocks back to back, an interval as each of its on and off parts; empty ones left out. */
export const profileShapes = (blocks: WorkoutBlock[]): ProfileShape[] => {
  const shapes: ProfileShape[] = [];
  let startMs = 0;
  const push = (durationMs: number, from: number, to: number, free = false) => {
    if (durationMs > 0) {
      shapes.push({ startMs, durationMs, from, to, free });
      startMs += durationMs;
    }
  };
  for (const block of blocks) {
    if (isIntervalBlock(block)) {
      for (let i = 0; i < block.repeat; i++) {
        push(block.onDuration, block.onPower, block.onPower);
        push(block.offDuration, block.offPower, block.offPower);
      }
    } else if (isRampBlock(block)) {
      push(block.duration, block.powerLow, block.powerHigh);
    } else if (isSteadyStateBlock(block)) {
      push(block.duration, block.power, block.power);
    } else if (isFreeRideBlock(block)) {
      push(block.duration, FREE_RIDE_LEVEL, FREE_RIDE_LEVEL, true);
    }
  }
  return shapes;
};

/**
 * The color palette for a power (fraction of FTP), by training zone: recovery, endurance,
 * tempo, threshold, VO2max, anaerobic.
 */
export const zonePalette = (power: number): string => {
  if (power < 0.55) return 'gray';
  if (power < 0.76) return 'blue';
  if (power < 0.9) return 'green';
  if (power < 1.05) return 'yellow';
  if (power < 1.2) return 'orange';
  return 'red';
};

/** A fraction of FTP as a whole percentage */
export const formatPower = (power: number): string => `${Math.round(power * 100)} %`;

/** A block in a few words, e.g. "3 × 0:30 at 120 %, 2:00 at 50 %" */
export const describeBlock = (block: WorkoutBlock): { kind: string; detail: string } => {
  if (isIntervalBlock(block)) {
    return {
      kind: 'Intervals',
      detail:
        `${block.repeat} × ${formatDuration(block.onDuration)} at ${formatPower(block.onPower)}, ` +
        `${formatDuration(block.offDuration)} at ${formatPower(block.offPower)}`,
    };
  }
  if (isRampBlock(block)) {
    return {
      kind: 'Ramp',
      detail: `${formatDuration(block.duration)}, ${formatPower(block.powerLow)} → ${formatPower(block.powerHigh)}`,
    };
  }
  if (isSteadyStateBlock(block)) {
    return {
      kind: 'Steady',
      detail: `${formatDuration(block.duration)} at ${formatPower(block.power)}`,
    };
  }
  if (isFreeRideBlock(block)) {
    return { kind: 'Free ride', detail: formatDuration(block.duration) };
  }
  return { kind: 'Unknown', detail: '' };
};
