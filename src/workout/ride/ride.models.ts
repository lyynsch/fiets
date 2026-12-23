import { Points } from '../liveRecording.models';
import { ErgOff, Intensity } from '../workoutProgress.models';
import { ProfileShape } from '../workoutProfile.models';

/**
 * What the ride screen works out from the workout's blocks, its progress and the live
 * recording. Pure, so it is tested without the backend (ride.models.test.ts).
 */

/** The interval being ridden: one stretch of the profile, an interval's on or off part */
export interface CurrentInterval {
  shape: ProfileShape;
  /** Counts down to 0 */
  remainingMs: number;
  /** The one after it, null for the last */
  next: ProfileShape | null;
}

/**
 * The interval at `elapsedMs` of workout time, null when there is none (no blocks, or the
 * workout is over). An interval runs from its start up to, not including, its end.
 */
export const currentInterval = (
  shapes: ProfileShape[],
  elapsedMs: number
): CurrentInterval | null => {
  const index = shapes.findIndex(
    (shape) => elapsedMs >= shape.startMs && elapsedMs < shape.startMs + shape.durationMs
  );
  if (index < 0) {
    return null;
  }
  const shape = shapes[index];
  return {
    shape,
    remainingMs: shape.startMs + shape.durationMs - elapsedMs,
    next: shapes[index + 1] ?? null,
  };
};

/** The time left of `totalMs` after `elapsedMs`, never below 0 */
export const remainingMs = (totalMs: number, elapsedMs: number): number =>
  Math.max(0, totalMs - elapsedMs);

/** m:ss, or h:mm:ss from an hour on. Rounds up, so a countdown shows 0:00 only at the end. */
export const formatCountdown = (ms: number): string => {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = String(total % 60).padStart(2, '0');
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, '0')}:${seconds}`
    : `${minutes}:${seconds}`;
};

/** W, `watts` adjusted by `intensity`, as the backend's `Intensity::apply` does */
export const applyIntensity = (watts: number, intensity: Intensity): number =>
  intensity.kind === 'offset'
    ? Math.max(0, watts + intensity.value)
    : Math.round((watts * intensity.value) / 100);

/**
 * W, what an interval targets at its start with `ftp` and `intensity`, null for a free ride or a
 * resistance.
 * The backend rounds the planned watts down first (`watts` in plan.rs), then applies the
 * intensity.
 */
export const intervalWatts = (
  shape: ProfileShape,
  ftp: number,
  intensity: Intensity
): number | null => (shape.free ? null : applyIntensity(Math.floor(shape.from * ftp), intensity));

/** How long after a target changes the power isn't judged: the trainer takes time to get there */
export const SETTLE_MS = 5_000;
/** The power the deviation compares: the average of this long, so the color doesn't flicker */
export const AVERAGE_MS = 3_000;

/** The average of the values from the last `windowMs` (by `tMs`), null without any */
export const rollingAverage = (points: Points<number>, windowMs: number): number | null => {
  const last = points.tMs[points.tMs.length - 1];
  if (last === undefined) {
    return null;
  }
  let sum = 0;
  let count = 0;
  for (let i = points.tMs.length - 1; i >= 0 && points.tMs[i] > last - windowMs; i--) {
    sum += points.values[i];
    count++;
  }
  return sum / count;
};

/**
 * How close the power is to the target: `onTarget` within 5 % (at least 10 W), `near` within
 * 10 % (at least 20 W), else `off`. `none`: nothing to judge (no target, no power, or the
 * target changed less than `SETTLE_MS` ago).
 */
export type DeviationLevel = 'onTarget' | 'near' | 'off' | 'none';

export interface Deviation {
  level: DeviationLevel;
  /** W, the power minus the target; null with `none` */
  differenceW: number | null;
}

const NONE: Deviation = { level: 'none', differenceW: null };

export const powerDeviation = ({
  powerW,
  targetW,
  sinceTargetChangeMs,
}: {
  /** The averaged power */
  powerW: number | null;
  targetW: number | null;
  /** null: unknown, judged as settled */
  sinceTargetChangeMs: number | null;
}): Deviation => {
  if (powerW === null || targetW === null || targetW <= 0) {
    return NONE;
  }
  if (sinceTargetChangeMs !== null && sinceTargetChangeMs < SETTLE_MS) {
    return NONE;
  }
  const differenceW = Math.round(powerW - targetW);
  const off = Math.abs(powerW - targetW);
  if (off <= Math.max(0.05 * targetW, 10)) {
    return { level: 'onTarget', differenceW };
  }
  if (off <= Math.max(0.1 * targetW, 20)) {
    return { level: 'near', differenceW };
  }
  return { level: 'off', differenceW };
};

/**
 * ms from the last change of the target to the last power reading, both by `tMs` in the live
 * recording. Null without either.
 */
export const sinceTargetChange = (
  targetPower: Points<number | null>,
  power: Points<number>
): number | null => {
  const changedAt = targetPower.tMs[targetPower.tMs.length - 1];
  const now = power.tMs[power.tMs.length - 1];
  return changedAt === undefined || now === undefined ? null : Math.max(0, now - changedAt);
};

/** %, what the trainer holds the first time ERG is turned off: hard enough to push against */
export const DEFAULT_ERG_OFF_RESISTANCE = 40;

/** Whether a stored value is a resistance: a whole % from 0 to 100 */
export const isResistance = (value: string): value is string =>
  /^\d{1,3}$/.test(value) && Number(value) <= 100;

/** The interval as it is ridden: a resistance instead of its power while ERG is off */
export const riddenShape = (shape: ProfileShape, ergOff: ErgOff | null): ProfileShape =>
  ergOff === null || shape.free ? shape : { ...shape, free: true, resistance: ergOff.resistance };

/** How much longer one tap makes the current interval */
export const EXTEND_MS = 30_000;

/** One step of the current interval's offset: W, or percentage points of a resistance */
export const OFFSET_STEP = 5;
/** The furthest the current interval's offset goes, up or down, in the same unit */
export const MAX_OFFSET = 100;

/** What the current interval's offset is in */
export const offsetUnit = (shape: ProfileShape | null): 'W' | '%' =>
  shape !== null && shape.resistance !== null ? '%' : 'W';

/**
 * The current interval's offset after `steps` more steps from `offset`. Unchanged at
 * `MAX_OFFSET`, when easing below the plan would leave the interval's lowest target no
 * power, when a resistance is at 0 or 100 % already, and for a free ride.
 */
export const stepOffset = (
  offset: number,
  steps: number,
  shape: ProfileShape,
  ftp: number,
  intensity: Intensity
): number => {
  const next = offset + steps * OFFSET_STEP;
  if (shape.resistance !== null) {
    // The backend stops at 0 and 100 %, so the last step there may be a part of one.
    const now = shape.resistance + offset;
    return (steps > 0 ? now < 100 : now > 0) ? next : offset;
  }
  if (shape.free) {
    return offset;
  }
  const lowest = applyIntensity(Math.floor(Math.min(shape.from, shape.to) * ftp), intensity);
  const allowed = Math.abs(next) <= MAX_OFFSET && (steps > 0 || next >= 0 || lowest + next > 0);
  return allowed ? next : offset;
};

/** The intensity the ride screen sets: a percentage of each target, 1 % a step */
export const MIN_PERCENT = 50;
export const MAX_PERCENT = 150;

/**
 * `intensity` as a percentage, `steps` % harder (negative: easier), kept within
 * `MIN_PERCENT`..`MAX_PERCENT`. An offset (set elsewhere) becomes the percentage that gives a
 * block at FTP the same power.
 */
export const stepPercent = (intensity: Intensity, steps: number, ftp: number): number => {
  const percent =
    intensity.kind === 'percent'
      ? intensity.value
      : Math.round(((ftp + intensity.value) * 100) / ftp);
  return Math.min(MAX_PERCENT, Math.max(MIN_PERCENT, percent + steps));
};
