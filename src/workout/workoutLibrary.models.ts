/** `WorkoutSummary` in src-tauri/src/ipc/library.rs: a workout in the library */
export interface WorkoutSummary {
  id: number;
  name: string;
  /** Unix ms */
  importedAt: number;
}

/** `SelectedWorkout` in src-tauri/src/ipc/library.rs: the workout the next start runs */
export interface SelectedWorkout {
  id: number;
  name: string;
  /** As the backend sends them, read with `asWorkoutBlock` */
  blocks: Record<string, unknown>[];
}
