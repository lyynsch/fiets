/** `PhaseDto` in src-tauri/src/ipc/workout.rs */
export type WorkoutPhase = 'running' | 'paused' | 'finished' | 'stopped';

/** `IntensityDto` in src-tauri/src/ipc/workout.rs */
export type Intensity =
  /** W added to each power target, negative makes the workout easier */
  | { kind: 'offset'; value: number }
  /** % of each power target, 100 is the workout as planned */
  | { kind: 'percent'; value: number };

export type IntensityKind = Intensity['kind'];

/** `ErgOffDto` in src-tauri/src/ipc/workout.rs */
export interface ErgOff {
  /** %, held instead of the power, before the interval's offset */
  resistance: number;
  /** W, what ERG would hold now */
  plannedPower: number;
}

/** `AddedTimeDto`: `atMs` ridden into the interval, its target stays as it was for `durationMs` */
export interface AddedTime {
  atMs: number;
  durationMs: number;
}

/** `LiveStepDto`: an interval with what the rider added to it */
export interface LiveStep {
  /** Index of the workout's interval that this is, or repeats: those with a duration, in order */
  planned: number;
  startMs: number;
  durationMs: number;
  added: AddedTime[];
}

/** `WorkoutProgressDto` in src-tauri/src/ipc/workout.rs */
export interface WorkoutProgress {
  phase: WorkoutPhase;
  /** Where in the workout: the time ridden plus what was skipped. Frozen while paused */
  elapsedMs: number;
  /** With what the rider added */
  totalMs: number;
  /** W. Null without a power target: a resistance, a free ride, a pause, or the workout ended */
  targetPower: number | null;
  /** % of the trainer's range, where it holds a resistance; null otherwise */
  targetResistance: number | null;
  /** rpm, the rider's cadence target. Null for none, while paused, or once ended */
  targetCadence: number | null;
  /** The message for the rider now. Null for none, while paused, or once ended */
  cue: string | null;
  /** W, the FTP the workout was started with */
  ftp: number;
  /** Applied to each power target, `targetPower` included */
  intensity: Intensity;
  /**
   * Added to the current interval's target, which includes it: W, or percentage points of
   * `targetResistance`; 0 again from the next on
   */
  stepOffset: number;
  /** Set while the rider has ERG off in an interval with a power target */
  ergOff: ErgOff | null;
  /** The current interval is held: it goes on, the time left standing still */
  held: boolean;
  /** How much longer repeating the current interval now makes the workout; 0 once it has ended */
  repeatMs: number;
  /** The intervals as they are now; null while they are the workout's, nothing added */
  steps: LiveStep[] | null;
  /** Paused until the rider pedals, not by them: before the start, or after they stopped */
  waitsForPedalling: boolean;
  /** Paused until the rider pedals for the first time: the workout hasn't started */
  waitsToStart: boolean;
}

/** Whether a workout is being ridden: running or paused */
export const isRiding = (progress: WorkoutProgress | null | undefined): boolean =>
  progress?.phase === 'running' || progress?.phase === 'paused';
