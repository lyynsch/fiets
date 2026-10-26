/** `Phase` in crates/velo-workout/src/runner.rs */
export type WorkoutPhase = 'running' | 'paused' | 'finished' | 'stopped';

/** `Intensity` in crates/velo-workout/src/intensity.rs */
export type Intensity =
  /** W added to each power target, negative makes the workout easier */
  | { kind: 'offset'; value: number }
  /** % of each power target, 100 is the workout as planned */
  | { kind: 'percent'; value: number };

export type IntensityKind = Intensity['kind'];

/** `WorkoutProgress` in src-tauri/src/ride/workout.rs */
export interface WorkoutProgress {
  phase: WorkoutPhase;
  /** Workout time, frozen while paused */
  elapsedMs: number;
  totalMs: number;
  /** W. Null while the trainer rides freely: a free ride, a pause, or the workout ended */
  targetPower: number | null;
  /** W, the FTP the workout was started with */
  ftp: number;
  /** Applied to each power target, `targetPower` included */
  intensity: Intensity;
}
