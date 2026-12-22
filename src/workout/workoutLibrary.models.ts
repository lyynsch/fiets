import type { BuiltInLink } from '@/library/builtIn.models';

/** `WorkoutCategoryDto` in src-tauri/src/ipc/library.rs: what kind of training a workout is */
export type WorkoutCategory =
  | 'recovery'
  | 'endurance'
  | 'tempo'
  | 'sweetSpot'
  | 'threshold'
  | 'vo2Max'
  | 'anaerobic'
  | 'sprint';

/** Every category, from the easiest to the hardest */
export const WORKOUT_CATEGORIES: { value: WorkoutCategory; label: string }[] = [
  { value: 'recovery', label: 'Recovery' },
  { value: 'endurance', label: 'Endurance' },
  { value: 'tempo', label: 'Tempo' },
  { value: 'sweetSpot', label: 'Sweet spot' },
  { value: 'threshold', label: 'Threshold' },
  { value: 'vo2Max', label: 'VO2 max' },
  { value: 'anaerobic', label: 'Anaerobic' },
  { value: 'sprint', label: 'Sprint' },
];

/** `WorkoutSummary` in src-tauri/src/ipc/library.rs: a workout in the library */
export interface WorkoutSummary {
  id: number;
  name: string;
  /** The whole workout, its blocks back to back */
  durationMs: number;
  /** Unix ms */
  importedAt: number;
  category: WorkoutCategory | null;
  /** By name */
  tags: string[];
  /** The built-in workout it was made from, its length changeable; null: none */
  builtIn: BuiltInLink | null;
}

/**
 * `SelectedWorkout` in src-tauri/src/ipc/library.rs: the workout the next start runs, and the
 * one being ridden while a workout runs
 */
export interface SelectedWorkout {
  /** The library workout's id */
  id: number | null;
  /** The plan it is ridden for, if any */
  plannedWorkoutId: number | null;
  name: string;
  /** As the backend sends them, read with `asWorkoutBlock` */
  blocks: Record<string, unknown>[];
  /** In time order */
  cues: Cue[];
}

/**
 * `CueDto` in src-tauri/src/ipc/workout.rs: a message for the rider during the workout,
 * `offsetMs` into the block at index `block` of the workout's blocks (a repeat group counts as
 * one block)
 */
export interface Cue {
  block: number;
  offsetMs: number;
  message: string;
  /** How long it is shown; null: until the next one, at most 10 s */
  durationMs: number | null;
}

/** `WorkoutDetail` in src-tauri/src/ipc/library.rs: a workout to look at, not selected */
export interface WorkoutDetail {
  id: number;
  name: string;
  /** The whole workout, its blocks back to back */
  durationMs: number;
  category: WorkoutCategory | null;
  /** By name */
  tags: string[];
  /** The built-in workout it was made from, its length changeable; null: none */
  builtIn: BuiltInLink | null;
  /** As the backend sends them, read with `asWorkoutBlock` */
  blocks: Record<string, unknown>[];
  /** In time order */
  cues: Cue[];
}
