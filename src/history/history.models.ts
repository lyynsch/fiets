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
  /** How hard the rider found it, null until they say */
  perceivedEffort: PerceivedEffort | null;
  /**
   * False for a ride another device recorded (synced): only this summary is here, its chart,
   * numbers and upload are on that device
   */
  recordedHere: boolean;
}

/** `PerceivedEffortDto` in src-tauri/src/ipc/history.rs: how hard a ride felt to the rider */
export type PerceivedEffort = 'easy' | 'moderate' | 'hard' | 'veryHard';

/** The efforts the rider picks from, easiest first, with their labels and colors */
export const PERCEIVED_EFFORTS: { value: PerceivedEffort; label: string; color: string }[] = [
  { value: 'easy', label: 'Easy', color: 'green' },
  { value: 'moderate', label: 'Moderate', color: 'yellow' },
  { value: 'hard', label: 'Hard', color: 'orange' },
  { value: 'veryHard', label: 'Very hard', color: 'red' },
];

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

/** `StepActionDto` in src-tauri/src/ipc/recording.rs: what the rider did to an interval */
export type StepAction =
  | { kind: 'extended'; byMs: number }
  /** Held from here on, until `letGo` */
  | { kind: 'held' }
  | { kind: 'letGo' }
  /** It comes once more, with the rest of its round, which takes `byMs` */
  | { kind: 'repeated'; byMs: number }
  | { kind: 'skipped'; leftMs: number }
  /** W, the interval's offset from here on */
  | { kind: 'powerOffset'; watts: number }
  /** Percentage points, the same of a resistance */
  | { kind: 'resistanceOffset'; percent: number }
  /** %, held instead of the interval's power */
  | { kind: 'ergOff'; resistance: number }
  | { kind: 'ergOn' };

/** `StepChangeDto` */
export interface StepChange {
  workoutMs: number;
  /** Index of the workout's interval that it is, or repeats */
  step: number;
  /** Where it starts in the workout as ridden: tells an interval from its repeats */
  stepStartMs: number;
  action: StepAction;
}

/** `CompletedWorkoutDetail`: a completed workout with its series, `get_completed_workout` */
export interface CompletedWorkoutDetail extends CompletedWorkoutSummary {
  /** W */
  ftp: number;
  stats: RideStats;
  pauses: Pause[];
  intensities: IntensityChangeDto[];
  stepChanges: StepChange[];
  /** How many intervals the workout has, as planned */
  stepCount: number;
  series: Series;
}

/**
 * What the rider is told at startup about the rides recovered from the last run
 * (`take_recovered_rides`): those it was recording when it closed. Null for none.
 */
export const recoveredRidesNotice = (
  count: number
): { title: string; description: string } | null => {
  if (count <= 0) {
    return null;
  }
  return count === 1
    ? {
        title: 'Ride recovered',
        description:
          'Fiets closed while it was recording or saving this ride. It is in the calendar.',
      }
    : {
        title: `${count} rides recovered`,
        description:
          'Fiets closed while it was recording or saving these rides. They are in the calendar.',
      };
};
