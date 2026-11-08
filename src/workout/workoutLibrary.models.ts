/** `WorkoutSummary` in src-tauri/src/ipc/library.rs: a workout in the library */
export interface WorkoutSummary {
  id: number;
  name: string;
  /** The whole workout, its blocks back to back */
  durationMs: number;
  /** Unix ms */
  importedAt: number;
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
}

/** `WorkoutDetail` in src-tauri/src/ipc/library.rs: a workout to look at, not selected */
export interface WorkoutDetail {
  id: number;
  name: string;
  /** The whole workout, its blocks back to back */
  durationMs: number;
  /** As the backend sends them, read with `asWorkoutBlock` */
  blocks: Record<string, unknown>[];
}
