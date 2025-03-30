export type SteadyState = {
  duration: number;
  power: number;
};

export type Ramp = {
  duration: number;
  powerLow: number;
  powerHigh: number;
};

export type Interval = {
  repeat: number;
  onPower: number;
  onDuration: number;
  offPower: number;
  offDuration: number;
};

export type FreeRide = {
  duration: number;
};

export type WorkoutBlock = SteadyState | Ramp | Interval | FreeRide;

export const isSteadyStateBlock = (block: WorkoutBlock): block is SteadyState => {
  return typeof block === 'object' && 'power' in block && 'duration' in block;
};

export const isRampBlock = (block: WorkoutBlock): block is Ramp => {
  return (
    typeof block === 'object' &&
    'duration' in block &&
    'powerLow' in block &&
    'powerHigh' in block &&
    Object.keys(block).length === 3
  );
};

export const isIntervalBlock = (block: WorkoutBlock): block is Interval => {
  return (
    typeof block === 'object' &&
    'repeat' in block &&
    'offPower' in block &&
    'offDuration' in block &&
    'onPower' in block &&
    'onDuration' in block &&
    Object.keys(block).length === 5
  );
};

export const isFreeRideBlock = (block: WorkoutBlock): block is FreeRide => {
  return typeof block === 'object' && 'duration' in block && Object.keys(block).length === 1;
};

export type WorkoutBlockType = 'steadystate' | 'ramp' | 'interval' | 'freeride';
export function asWorkoutBlock(data: Record<string, unknown>): WorkoutBlock {
  const type = (data['type'] as string).toLowerCase() as WorkoutBlockType;
  switch (type) {
    case 'steadystate':
      return { duration: data['duration_ms'] as number, power: data['power'] as number };
    case 'ramp':
      return {
        duration: data['duration_ms'] as number,
        powerLow: data['power_low'] as number,
        powerHigh: data['power_high'] as number,
      };
    case 'interval':
      return {
        repeat: data['repeat'] as number,
        onDuration: data['on_duration_ms'] as number,
        onPower: data['on_power'] as number,
        offDuration: data['off_duration_ms'] as number,
        offPower: data['off_power'] as number,
      };
    case 'freeride':
      return { duration: data['duration_ms'] as number };
    default:
      throw new Error(`Unknown block type: ${data['type']}`);
  }
}
