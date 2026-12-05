import { IntensityChangeDto, Pause, Series } from '@/workout/liveRecording.models';

/** `WorkoutEnd` in src-tauri/src/ipc/history.rs */
export type WorkoutEnd = 'finished' | 'stopped' | 'recovered';

export const END_LABELS: Record<WorkoutEnd, string> = {
  finished: 'Finished',
  stopped: 'Stopped',
  recovered: 'Recovered',
};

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
  /** The library workout it was ridden from, null once deleted */
  workoutId: number | null;
  /** The plan it was ridden for, null if none or once deleted */
  plannedWorkoutId: number | null;
  /** Its upload to intervals.icu, null if it was never meant to go there */
  upload: RideUpload | null;
}

/** `UploadDto` in src-tauri/src/ipc/history.rs: where a ride's upload to intervals.icu stands */
export interface RideUpload {
  status: 'pending' | 'uploaded' | 'failed';
  /** intervals.icu's activity, once uploaded (if it said) */
  activityId: string | null;
  /** Why the last attempt failed */
  error: string | null;
}

/** `RideStatsDto`: what a ride amounts to over its workout time, null for what wasn't sent */
export interface RideStats {
  /** m */
  distanceM: number | null;
  /** W */
  averagePowerW: number | null;
  /** W */
  maxPowerW: number | null;
  /** W */
  normalizedPowerW: number | null;
  intensityFactor: number | null;
  trainingStressScore: number | null;
  workKj: number | null;
  averageHeartRateBpm: number | null;
  maxHeartRateBpm: number | null;
  averageCadenceRpm: number | null;
}

/** `CompletedWorkoutDetail`: a completed workout with its series, `get_completed_workout` */
export interface CompletedWorkoutDetail extends CompletedWorkoutSummary {
  /** W */
  ftp: number;
  stats: RideStats;
  pauses: Pause[];
  intensities: IntensityChangeDto[];
  series: Series;
}
