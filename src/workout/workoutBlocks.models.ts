/**
 * A workout's blocks as the frontend works with them. Durations are ms, powers fractions of
 * FTP, cadences rpm (null: no cadence target). `BlockDto` in src-tauri/src/ipc/workout.rs.
 */

export type SteadyState = {
  type: 'steadyState';
  duration: number;
  power: number;
  cadence: number | null;
};

export type Ramp = {
  type: 'ramp';
  duration: number;
  powerLow: number;
  powerHigh: number;
  cadence: number | null;
};

export type Interval = {
  type: 'interval';
  repeat: number;
  onPower: number;
  onDuration: number;
  onCadence: number | null;
  offPower: number;
  offDuration: number;
  offCadence: number | null;
};

export type FreeRide = {
  type: 'freeRide';
  duration: number;
  cadence: number | null;
};

/** ERG off: the trainer holds a resistance, and the power is up to the rider */
export type Resistance = {
  type: 'resistance';
  duration: number;
  /** % of the trainer's resistance range, whole, 0 to 100 */
  percent: number;
  cadence: number | null;
};

/** `blocks` back to back, `repeat` times. Fiets doesn't put one group inside another. */
export type RepeatGroup = {
  type: 'repeat';
  repeat: number;
  blocks: WorkoutStep[];
};

/** A block that isn't a repeat group: what a group holds */
export type WorkoutStep = SteadyState | Ramp | Interval | FreeRide | Resistance;

export type WorkoutBlock = WorkoutStep | RepeatGroup;

export type WorkoutBlockType = WorkoutBlock['type'];
export type WorkoutStepType = WorkoutStep['type'];

const cadenceOf = (value: unknown): number | null => (typeof value === 'number' ? value : null);

/** A block as the backend sends it (`BlockDto`: tagged by `type`, snake_case fields). */
export function asWorkoutBlock(data: Record<string, unknown>): WorkoutBlock {
  switch (data['type']) {
    case 'steadyState':
      return {
        type: 'steadyState',
        duration: data['duration_ms'] as number,
        power: data['power'] as number,
        cadence: cadenceOf(data['cadence']),
      };
    case 'ramp':
      return {
        type: 'ramp',
        duration: data['duration_ms'] as number,
        powerLow: data['power_low'] as number,
        powerHigh: data['power_high'] as number,
        cadence: cadenceOf(data['cadence']),
      };
    case 'interval':
      return {
        type: 'interval',
        repeat: data['repeat'] as number,
        onDuration: data['on_duration_ms'] as number,
        onPower: data['on_power'] as number,
        onCadence: cadenceOf(data['on_cadence']),
        offDuration: data['off_duration_ms'] as number,
        offPower: data['off_power'] as number,
        offCadence: cadenceOf(data['off_cadence']),
      };
    case 'freeRide':
      return {
        type: 'freeRide',
        duration: data['duration_ms'] as number,
        cadence: cadenceOf(data['cadence']),
      };
    case 'resistance':
      return {
        type: 'resistance',
        duration: data['duration_ms'] as number,
        percent: data['percent'] as number,
        cadence: cadenceOf(data['cadence']),
      };
    case 'repeat':
      return {
        type: 'repeat',
        repeat: data['repeat'] as number,
        // The backend never nests groups in what it stores from the editor; a nested one from
        // elsewhere is kept, and refused on save.
        blocks: (data['blocks'] as Record<string, unknown>[]).map(asWorkoutBlock) as WorkoutStep[],
      };
    default:
      throw new Error(`Unknown block type: ${String(data['type'])}`);
  }
}

/** A block as `create_workout` and `update_workout` take it (`BlockDto`). */
export function toBlockDto(block: WorkoutBlock): Record<string, unknown> {
  switch (block.type) {
    case 'steadyState':
      return {
        type: 'steadyState',
        duration_ms: block.duration,
        power: block.power,
        cadence: block.cadence,
      };
    case 'ramp':
      return {
        type: 'ramp',
        duration_ms: block.duration,
        power_low: block.powerLow,
        power_high: block.powerHigh,
        cadence: block.cadence,
      };
    case 'interval':
      return {
        type: 'interval',
        repeat: block.repeat,
        on_power: block.onPower,
        on_duration_ms: block.onDuration,
        on_cadence: block.onCadence,
        off_power: block.offPower,
        off_duration_ms: block.offDuration,
        off_cadence: block.offCadence,
      };
    case 'freeRide':
      return { type: 'freeRide', duration_ms: block.duration, cadence: block.cadence };
    case 'resistance':
      return {
        type: 'resistance',
        duration_ms: block.duration,
        percent: block.percent,
        cadence: block.cadence,
      };
    case 'repeat':
      return { type: 'repeat', repeat: block.repeat, blocks: block.blocks.map(toBlockDto) };
  }
}

/** How long a block lasts, ms: an interval's and a group's repeats included */
export const blockDuration = (block: WorkoutBlock): number => {
  switch (block.type) {
    case 'interval':
      return block.repeat * (block.onDuration + block.offDuration);
    case 'repeat':
      return block.repeat * totalDuration(block.blocks);
    default:
      return block.duration;
  }
};

/** The blocks back to back, ms */
export const totalDuration = (blocks: WorkoutBlock[]): number =>
  blocks.reduce((sum, block) => sum + blockDuration(block), 0);
