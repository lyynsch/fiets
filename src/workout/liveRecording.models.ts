import { Intensity, WorkoutPhase } from './workoutProgress.models';

/** `PointsDto` in src-tauri/src/ipc/recording.rs: columns of the same length */
export interface Points<T> {
  /** ms since the start, pauses included */
  tMs: number[];
  /** The time ridden, frozen while paused */
  workoutMs: number[];
  values: T[];
}

/** `SeriesDto` */
export interface Series {
  /** W */
  power: Points<number>;
  /** rpm */
  cadence: Points<number>;
  /** km/h */
  speed: Points<number>;
  /** m, the trainer's total */
  distance: Points<number>;
  /** bpm, null: no skin contact */
  heartRate: Points<number | null>;
  /** W, null: the target was free */
  targetPower: Points<number | null>;
}

/** `PauseDto` */
export interface Pause {
  startMs: number;
  /** null while still paused */
  endMs: number | null;
  /** The workout time it paused at */
  workoutMs: number;
}

/** `IntensityChangeDto` */
export interface IntensityChangeDto {
  atMs: number;
  workoutMs: number;
  intensity: Intensity;
}

/**
 * `SkipDto`: the rest of an interval was skipped. From here on the place in the workout is
 * ahead of `workoutMs`, the time ridden.
 */
export interface Skip {
  atMs: number;
  workoutMs: number;
  /** Where in the workout it went on, ms from its start with what the rider had added */
  toMs: number;
}

/** `LiveRecording`: the recording so far, `get_live_recording` */
export interface LiveRecording {
  recordingId: string;
  /** The last event in it; `recording_update`s after it follow on */
  lastSeq: number;
  workoutName: string;
  /** Unix ms */
  startedAt: number;
  /** W */
  ftp: number;
  pauses: Pause[];
  intensities: IntensityChangeDto[];
  skips: Skip[];
  series: Series;
}

/** `RecordingUpdateEvent`: a value missing from a measurement is null */
export type RecordingUpdateEvent =
  | { kind: 'started' }
  | {
      kind: 'trainer';
      power: number | null;
      cadence: number | null;
      speed: number | null;
      distance: number | null;
    }
  | { kind: 'heartRate'; bpm: number | null }
  | { kind: 'paused' }
  | { kind: 'resumed' }
  | { kind: 'intensityChanged'; intensity: Intensity }
  | { kind: 'skipped'; toMs: number }
  /** What the rider did to an interval: only a finished ride shows it */
  | { kind: 'stepChanged' }
  | { kind: 'targetChanged'; power: number | null }
  | { kind: 'ended'; phase: WorkoutPhase };

/** `RecordingUpdate`: one event, the `recording_update` event's payload */
export interface RecordingUpdate {
  recordingId: string;
  seq: number;
  tMs: number;
  workoutMs: number;
  event: RecordingUpdateEvent;
}

/**
 * What an update does to the recording: the recording with it applied, `skip` for one it has
 * already, or `refetch` when it can't follow on (another recording, or updates were dropped).
 */
export type Applied = LiveRecording | 'skip' | 'refetch';

/**
 * Applies the updates that came while `recording` was fetched: those it has already are
 * skipped. `refetch` is true when one can't follow on, and the rest are left out.
 */
export const catchUp = (
  recording: LiveRecording,
  updates: RecordingUpdate[],
): { recording: LiveRecording; refetch: boolean } => {
  let current = recording;
  for (const update of updates) {
    const applied = applyUpdate(current, update);
    if (applied === 'refetch') {
      return { recording: current, refetch: true };
    }
    if (applied !== 'skip') {
      current = applied;
    }
  }
  return { recording: current, refetch: false };
};

/**
 * Applies the next update, as the backend's `RecordBuilder` does: a value that is null adds
 * no point to its series.
 */
export const applyUpdate = (recording: LiveRecording, update: RecordingUpdate): Applied => {
  if (update.recordingId !== recording.recordingId) {
    return 'refetch';
  }
  if (update.seq <= recording.lastSeq) {
    return 'skip';
  }
  if (update.seq !== recording.lastSeq + 1) {
    return 'refetch';
  }

  const { tMs, workoutMs, event } = update;
  const push = <T>(points: Points<T>, value: T): Points<T> => ({
    tMs: [...points.tMs, tMs],
    workoutMs: [...points.workoutMs, workoutMs],
    values: [...points.values, value],
  });
  const pushIfSent = (points: Points<number>, value: number | null) =>
    value === null ? points : push(points, value);
  const closePause = () =>
    recording.pauses.map((pause) => (pause.endMs === null ? { ...pause, endMs: tMs } : pause));

  const next: LiveRecording = { ...recording, lastSeq: update.seq };
  const series = recording.series;
  switch (event.kind) {
    case 'started':
    case 'stepChanged':
      break;
    case 'trainer':
      next.series = {
        ...series,
        power: pushIfSent(series.power, event.power),
        cadence: pushIfSent(series.cadence, event.cadence),
        speed: pushIfSent(series.speed, event.speed),
        distance: pushIfSent(series.distance, event.distance),
      };
      break;
    case 'heartRate':
      next.series = { ...series, heartRate: push(series.heartRate, event.bpm) };
      break;
    case 'paused':
      if (!recording.pauses.some((pause) => pause.endMs === null)) {
        next.pauses = [...recording.pauses, { startMs: tMs, endMs: null, workoutMs }];
      }
      break;
    case 'resumed':
    case 'ended':
      next.pauses = closePause();
      break;
    case 'intensityChanged':
      next.intensities = [
        ...recording.intensities,
        { atMs: tMs, workoutMs, intensity: event.intensity },
      ];
      break;
    case 'skipped':
      next.skips = [...recording.skips, { atMs: tMs, workoutMs, toMs: event.toMs }];
      break;
    case 'targetChanged':
      next.series = { ...series, targetPower: push(series.targetPower, event.power) };
      break;
  }
  return next;
};

/** Where in the workout a point was recorded */
export interface Place {
  /** ms from the workout's start, with what the rider added */
  ms: number;
  /** The first point after a skip: a line to it would cross what wasn't ridden */
  afterSkip: boolean;
}

/** Where in the workout each of `points` was recorded: the time ridden plus what was skipped */
export const placesInWorkout = (points: Points<unknown>, skips: Skip[]): Place[] => {
  let passed = 0;
  let aheadMs = 0;
  return points.workoutMs.map((workoutMs, i) => {
    let afterSkip = false;
    while (passed < skips.length && points.tMs[i] >= skips[passed].atMs) {
      aheadMs = skips[passed].toMs - skips[passed].workoutMs;
      passed++;
      afterSkip = true;
    }
    return { ms: workoutMs + aheadMs, afterSkip };
  });
};

/** The time ridden as m:ss, also from an hour on, as on the recording's charts */
export const formatWorkoutTime = (ms: number): string => {
  const seconds = Math.floor(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
};
