import { IntensityChangeDto, Pause, Series } from '@/workout/liveRecording.models';

/** `WorkoutEnd` in src-tauri/src/ipc/history.rs */
export type WorkoutEnd = 'finished' | 'stopped' | 'recovered';

/** `CompletedWorkoutSummary`: a completed workout in the history list */
export interface CompletedWorkoutSummary {
  id: number;
  /** The library workout's name, null once it is deleted */
  workoutName: string | null;
  /** Unix ms */
  startedAt: number;
  /** Unix ms */
  endedAt: number;
  end: WorkoutEnd;
  /** Pauses included */
  elapsedMs: number;
  pausedMs: number;
  /** Elapsed minus paused */
  workoutMs: number;
}

/** `CompletedWorkoutDetail`: a completed workout with its series, `get_completed_workout` */
export interface CompletedWorkoutDetail extends CompletedWorkoutSummary {
  /** W */
  ftp: number;
  pauses: Pause[];
  intensities: IntensityChangeDto[];
  series: Series;
}
