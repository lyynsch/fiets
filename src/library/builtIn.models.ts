import { WorkoutCategory } from '@/workout/workoutLibrary.models';

/**
 * `BuiltInWorkoutDto` in src-tauri/src/ipc/built_in.rs: a built-in workout made at one length,
 * with the lengths it can be made at
 */
export interface BuiltInWorkout {
  builtInId: string;
  name: string;
  category: WorkoutCategory;
  description: string;
  /** The lengths a rider can pick, minutes, shortest first */
  offeredMinutes: number[];
  /** The length it is made at, minutes */
  minutes: number;
  durationMs: number;
  /** null: one steady effort */
  mainSet: MainSet | null;
  /** In the main set's efforts (all of a steady main part) */
  workMs: number;
  /** As the backend sends them, read with `asWorkoutBlock` */
  blocks: Record<string, unknown>[];
}

/**
 * `MainSetDto`: `sets` × `reps` efforts of `effortMs` at `power` (an over-under's over,
 * `underPower` its under), each followed by `restMs` easy
 */
export interface MainSet {
  sets: number;
  reps: number;
  effortMs: number;
  /** Fraction of FTP */
  power: number;
  underPower: number | null;
  restMs: number;
  /** Between two sets, 0 for one set */
  setRestMs: number;
}

/**
 * `BuiltInLinkDto`: the built-in workout a saved or planned one was made from, at what length,
 * and the lengths it can be made at instead
 */
export interface BuiltInLink {
  builtInId: string;
  minutes: number;
  offeredMinutes: number[];
}

/** A ride's length: "45 min", "1 h", "1 h 30" */
export const formatMinutes = (minutes: number): string => {
  if (minutes < 60) {
    return `${minutes} min`;
  }
  const rest = minutes % 60;
  return rest === 0
    ? `${Math.floor(minutes / 60)} h`
    : `${Math.floor(minutes / 60)} h ${String(rest).padStart(2, '0')}`;
};

/** An effort's or a rest's length: "30 s", "4 min", "1:30 min" */
export const formatSpan = (ms: number): string => {
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) {
    return `${seconds} s`;
  }
  const rest = seconds % 60;
  return rest === 0
    ? `${seconds / 60} min`
    : `${Math.floor(seconds / 60)}:${String(rest).padStart(2, '0')} min`;
};

const percent = (power: number) => `${Math.round(power * 100)} %`;

/**
 * The main set in a line: "5 × 4 min at 115 %", "2 × 12 × 30 s at 120 %", "3 × 12 min
 * over-unders 95/105 %"; a steady one "Steady".
 */
export const describeMainSet = (mainSet: MainSet | null): string => {
  if (mainSet === null) {
    return 'Steady';
  }
  const count = mainSet.sets > 1 ? `${mainSet.sets} × ${mainSet.reps}` : `${mainSet.reps}`;
  const at =
    mainSet.underPower === null
      ? `at ${percent(mainSet.power)}`
      : `over-unders ${Math.round(mainSet.underPower * 100)}/${percent(mainSet.power)}`;
  return `${count} × ${formatSpan(mainSet.effortMs)} ${at}`;
};

/** What follows each effort, and each set: "4 min easy after each, 8 min between sets" */
export const describeRests = (mainSet: MainSet): string => {
  const rest = `${formatSpan(mainSet.restMs)} easy after each`;
  return mainSet.sets > 1 ? `${rest}, ${formatSpan(mainSet.setRestMs)} between sets` : rest;
};

/**
 * The offered length nearest `minutes` (the first of two as near), so a slider of offered
 * lengths can start at any length a workout was made at
 */
export const nearestOffered = (offered: number[], minutes: number): number =>
  offered.reduce(
    (best, candidate) =>
      Math.abs(candidate - minutes) < Math.abs(best - minutes) ? candidate : best,
    offered[0] ?? minutes
  );
