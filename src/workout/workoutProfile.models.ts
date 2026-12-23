import { formatDuration } from '@/calendar/calendar.models';
import { WorkoutBlock, totalDuration } from './workoutBlocks.models';
import { AddedTime, LiveStep } from './workoutProgress.models';

/**
 * One stretch of the profile: `from` to `to` (fractions of FTP) over `durationMs`, from
 * `startMs`. A free ride or a resistance has no power target (`free`) and is drawn at
 * `FREE_RIDE_LEVEL`; `resistance` is its % of the trainer's range (null: not one). `block` is the index
 * of the top-level block it belongs to, `cadence` its target in rpm (null: none). `added` is the
 * time the rider added to it, part of `durationMs`.
 */
export interface ProfileShape {
  startMs: number;
  durationMs: number;
  from: number;
  to: number;
  free: boolean;
  resistance: number | null;
  block: number;
  cadence: number | null;
  added?: AddedTime[];
}

/** Where a free ride is drawn, as a fraction of FTP */
export const FREE_RIDE_LEVEL = 0.5;

/**
 * The blocks back to back, an interval as each of its on and off parts, a repeat group as its
 * blocks again and again; empty ones left out.
 */
export const profileShapes = (blocks: WorkoutBlock[]): ProfileShape[] => {
  const shapes: ProfileShape[] = [];
  let startMs = 0;
  let index = 0;
  const push = (
    durationMs: number,
    from: number,
    to: number,
    cadence: number | null,
    free = false,
    resistance: number | null = null
  ) => {
    if (durationMs > 0) {
      shapes.push({ startMs, durationMs, from, to, free, resistance, block: index, cadence });
      startMs += durationMs;
    }
  };
  const layOut = (block: WorkoutBlock) => {
    switch (block.type) {
      case 'interval':
        for (let i = 0; i < block.repeat; i++) {
          push(block.onDuration, block.onPower, block.onPower, block.onCadence);
          push(block.offDuration, block.offPower, block.offPower, block.offCadence);
        }
        break;
      case 'ramp':
        push(block.duration, block.powerLow, block.powerHigh, block.cadence);
        break;
      case 'steadyState':
        push(block.duration, block.power, block.power, block.cadence);
        break;
      case 'freeRide':
        push(block.duration, FREE_RIDE_LEVEL, FREE_RIDE_LEVEL, block.cadence, true);
        break;
      case 'resistance':
        push(block.duration, FREE_RIDE_LEVEL, FREE_RIDE_LEVEL, block.cadence, true, block.percent);
        break;
      case 'repeat':
        for (let i = 0; i < block.repeat; i++) {
          block.blocks.forEach(layOut);
        }
        break;
    }
  };
  blocks.forEach((block, i) => {
    index = i;
    layOut(block);
  });
  return shapes;
};

/**
 * The workout's shapes as they are ridden: `steps` with the time and the repeats the rider
 * added. As planned with null.
 */
export const liveShapes = (planned: ProfileShape[], steps: LiveStep[] | null): ProfileShape[] =>
  steps === null
    ? planned
    : steps.flatMap(({ planned: index, startMs, durationMs, added }) => {
        const shape = planned[index];
        return shape ? [{ ...shape, startMs, durationMs, added }] : [];
      });

/**
 * The top of a shape, as points in time at a fraction of FTP. A ramp stays level for the time
 * the rider added, then goes on.
 */
export const shapeOutline = (shape: ProfileShape): { ms: number; level: number }[] => {
  const { startMs, durationMs, from, to, added = [] } = shape;
  const plannedMs = durationMs - added.reduce((sum, time) => sum + time.durationMs, 0);
  let addedBefore = 0;
  const level = added.flatMap((time) => {
    const at = from + ((to - from) * (time.atMs - addedBefore)) / plannedMs;
    addedBefore += time.durationMs;
    return [
      { ms: startMs + time.atMs, level: at },
      { ms: startMs + time.atMs + time.durationMs, level: at },
    ];
  });
  return [{ ms: startMs, level: from }, ...level, { ms: startMs + durationMs, level: to }];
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

/**
 * The color token for a power's zone: its palette's solid color, but a mid grey for recovery,
 * whose solid is black or white and would stand out most.
 */
export const zoneColor = (power: number): string => {
  const palette = zonePalette(power);
  return palette === 'gray' ? 'gray.400' : `${palette}.solid`;
};

/** A color token as a CSS variable, for SVG */
export const tokenVar = (token: string): string =>
  `var(--chakra-colors-${token.replace('.', '-')})`;

/** A fraction of FTP as a whole percentage */
export const formatPower = (power: number): string => `${Math.round(power * 100)} %`;

const withCadence = (text: string, cadence: number | null) =>
  cadence === null ? text : `${text} @ ${cadence} rpm`;

/** The kind of a block, as a badge shows it */
export const blockKind = (block: WorkoutBlock): string => {
  switch (block.type) {
    case 'interval':
      return 'Intervals';
    case 'ramp':
      return 'Ramp';
    case 'steadyState':
      return 'Steady';
    case 'freeRide':
      return 'Free ride';
    case 'resistance':
      return 'Resistance';
    case 'repeat':
      return 'Repeat';
  }
};

/** A block in a few words, e.g. "3 × 0:30 at 120 % @ 100 rpm, 2:00 at 50 %" */
export const describeBlock = (block: WorkoutBlock): { kind: string; detail: string } => {
  const kind = blockKind(block);
  switch (block.type) {
    case 'interval':
      return {
        kind,
        detail:
          `${block.repeat} × ` +
          withCadence(
            `${formatDuration(block.onDuration)} at ${formatPower(block.onPower)}`,
            block.onCadence
          ) +
          ', ' +
          withCadence(
            `${formatDuration(block.offDuration)} at ${formatPower(block.offPower)}`,
            block.offCadence
          ),
      };
    case 'ramp':
      return {
        kind,
        detail: withCadence(
          `${formatDuration(block.duration)}, ${formatPower(block.powerLow)} → ${formatPower(block.powerHigh)}`,
          block.cadence
        ),
      };
    case 'steadyState':
      return {
        kind,
        detail: withCadence(
          `${formatDuration(block.duration)} at ${formatPower(block.power)}`,
          block.cadence
        ),
      };
    case 'freeRide':
      return { kind, detail: withCadence(formatDuration(block.duration), block.cadence) };
    case 'resistance':
      return {
        kind,
        detail: withCadence(
          `${formatDuration(block.duration)} at ${block.percent} %, ERG off`,
          block.cadence
        ),
      };
    case 'repeat':
      return {
        kind,
        detail: `${block.repeat} × ${formatDuration(totalDuration(block.blocks))}`,
      };
  }
};
