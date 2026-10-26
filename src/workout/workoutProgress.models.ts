/** `Phase` in crates/velo-workout/src/runner.rs */
export type WorkoutPhase = 'running' | 'paused' | 'finished' | 'stopped';

/** `WorkoutProgress` in src-tauri/src/ride/workout.rs */
export interface WorkoutProgress {
  phase: WorkoutPhase;
  /** Workout time, frozen while paused */
  elapsedMs: number;
  totalMs: number;
  /** W. Null while the trainer rides freely: a free ride, a pause, or the workout ended */
  targetPower: number | null;
}
