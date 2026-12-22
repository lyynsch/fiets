import { describe, expect, it } from 'vitest';
import { Points } from '../liveRecording.models';
import { ProfileShape } from '../workoutProfile.models';
import { Intensity } from '../workoutProgress.models';
import {
  applyIntensity,
  currentInterval,
  formatCountdown,
  intervalWatts,
  isResistance,
  offsetUnit,
  powerDeviation,
  remainingMs,
  riddenShape,
  rollingAverage,
  sinceTargetChange,
  stepOffset,
  stepPercent,
} from './ride.models';

const shape = (startMs: number, durationMs: number, power: number, free = false): ProfileShape => ({
  startMs,
  durationMs,
  from: power,
  to: power,
  free,
  resistance: null,
  block: 0,
  cadence: null,
});

const points = <T>(entries: Array<[number, T]>): Points<T> => ({
  tMs: entries.map(([t]) => t),
  workoutMs: entries.map(([t]) => t),
  values: entries.map(([, v]) => v),
});

describe('currentInterval', () => {
  const shapes = [shape(0, 60_000, 0.5), shape(60_000, 30_000, 1.1), shape(90_000, 30_000, 0.5)];

  it('counts the interval down and tells the next one', () => {
    expect(currentInterval(shapes, 70_000)).toEqual({
      shape: shapes[1],
      remainingMs: 20_000,
      next: shapes[2],
    });
  });

  it('starts an interval at its start, not at the end of the one before', () => {
    expect(currentInterval(shapes, 60_000)?.shape).toBe(shapes[1]);
    expect(currentInterval(shapes, 59_999)?.remainingMs).toBe(1);
  });

  it('has no next interval in the last one', () => {
    expect(currentInterval(shapes, 100_000)?.next).toBeNull();
  });

  it('is null once the workout is over, and without blocks', () => {
    expect(currentInterval(shapes, 120_000)).toBeNull();
    expect(currentInterval([], 0)).toBeNull();
  });
});

describe('remainingMs and formatCountdown', () => {
  it('counts down to 0 and not below', () => {
    expect(remainingMs(2_700_000, 1_390_000)).toBe(1_310_000);
    expect(remainingMs(2_700_000, 2_800_000)).toBe(0);
  });

  it('rounds up, so 0:00 shows only at the end', () => {
    expect(formatCountdown(1_310_000)).toBe('21:50');
    expect(formatCountdown(500)).toBe('0:01');
    expect(formatCountdown(0)).toBe('0:00');
    expect(formatCountdown(-1_000)).toBe('0:00');
  });

  it('shows hours from an hour on', () => {
    expect(formatCountdown(3_725_000)).toBe('1:02:05');
  });
});

describe('applyIntensity and intervalWatts', () => {
  it('adjusts watts as the backend does', () => {
    expect(applyIntensity(250, { kind: 'percent', value: 104 })).toBe(260);
    expect(applyIntensity(125, { kind: 'percent', value: 102 })).toBe(128);
    expect(applyIntensity(250, { kind: 'offset', value: -10 })).toBe(240);
    expect(applyIntensity(5, { kind: 'offset', value: -10 })).toBe(0);
  });

  it('rounds the planned watts down before the intensity, and has none for a free ride', () => {
    const percent = { kind: 'percent', value: 100 } as const;
    expect(intervalWatts(shape(0, 1, 0.555), 250, percent)).toBe(138);
    expect(intervalWatts(shape(0, 1, 0.5, true), 250, percent)).toBeNull();
  });
});

describe('rollingAverage', () => {
  it('averages the last 3 s of values', () => {
    const power = points([
      [0, 100],
      [1_000, 200],
      [2_000, 220],
      [3_000, 240],
    ]);
    expect(rollingAverage(power, 3_000)).toBe(220);
  });

  it('is null without values', () => {
    expect(rollingAverage(points<number>([]), 3_000)).toBeNull();
  });
});

describe('powerDeviation', () => {
  const settled = { targetW: 250, sinceTargetChangeMs: 10_000 };

  it('is on target within 5 %, near within 10 %, else off', () => {
    expect(powerDeviation({ ...settled, powerW: 262 })).toEqual({
      level: 'onTarget',
      differenceW: 12,
    });
    expect(powerDeviation({ ...settled, powerW: 230 })).toEqual({
      level: 'near',
      differenceW: -20,
    });
    expect(powerDeviation({ ...settled, powerW: 280 }).level).toBe('off');
  });

  it('allows at least 10 W and 20 W at low targets', () => {
    const low = { targetW: 80, sinceTargetChangeMs: 10_000 };
    expect(powerDeviation({ ...low, powerW: 90 }).level).toBe('onTarget');
    expect(powerDeviation({ ...low, powerW: 100 }).level).toBe('near');
    expect(powerDeviation({ ...low, powerW: 101 }).level).toBe('off');
  });

  it('judges nothing while the target settles, without a target or without power', () => {
    const none = { level: 'none', differenceW: null };
    expect(powerDeviation({ powerW: 100, targetW: 250, sinceTargetChangeMs: 4_999 })).toEqual(none);
    expect(powerDeviation({ ...settled, powerW: 100, targetW: null })).toEqual(none);
    expect(powerDeviation({ ...settled, powerW: null })).toEqual(none);
  });
});

describe('sinceTargetChange', () => {
  it('is the time from the last target change to the last power reading', () => {
    const targets = points<number | null>([
      [0, 100],
      [60_000, 250],
    ]);
    const power = points([[63_000, 240]]);
    expect(sinceTargetChange(targets, power)).toBe(3_000);
    expect(sinceTargetChange(points<number | null>([]), power)).toBeNull();
  });
});

describe('stepPercent', () => {
  it('steps by 1 % within 50 % to 150 %', () => {
    expect(stepPercent({ kind: 'percent', value: 100 }, 1, 250)).toBe(101);
    expect(stepPercent({ kind: 'percent', value: 100 }, -3, 250)).toBe(97);
    expect(stepPercent({ kind: 'percent', value: 150 }, 1, 250)).toBe(150);
    expect(stepPercent({ kind: 'percent', value: 50 }, -1, 250)).toBe(50);
  });

  it('turns an offset into the percentage that keeps a block at FTP', () => {
    expect(stepPercent({ kind: 'offset', value: 10 }, 1, 250)).toBe(105);
  });
});

describe('riddenShape', () => {
  const ergOff = { resistance: 40, plannedPower: 250 };

  it('is a resistance while ERG is off, so its offset is in %', () => {
    const ridden = riddenShape(shape(0, 60_000, 1), ergOff);
    expect(offsetUnit(ridden)).toBe('%');
    expect(stepOffset(0, 1, ridden, 250, { kind: 'percent', value: 100 })).toBe(5);
  });

  it('is the interval itself with ERG on, and for a free ride', () => {
    const steady = shape(0, 60_000, 1);
    const free = shape(0, 60_000, 0, true);
    expect(riddenShape(steady, null)).toBe(steady);
    expect(riddenShape(free, ergOff)).toBe(free);
  });
});

describe('isResistance', () => {
  it('takes a whole % from 0 to 100', () => {
    expect(['0', '40', '100'].every(isResistance)).toBe(true);
    expect(['', '-5', '101', '4.5', 'NaN'].some(isResistance)).toBe(false);
  });
});

describe('stepOffset', () => {
  const shape = {
    startMs: 0,
    durationMs: 60_000,
    from: 0.5,
    to: 0.5,
    free: false,
    resistance: null,
    block: 0,
    cadence: null,
  };
  const planned: Intensity = { kind: 'percent', value: 100 };

  it('goes in steps of 5 W, up to 100 W', () => {
    expect(stepOffset(0, 1, shape, 200, planned)).toBe(5);
    expect(stepOffset(5, -2, shape, 200, planned)).toBe(-5);
    expect(stepOffset(100, 1, shape, 200, planned)).toBe(100);
  });

  it("leaves the interval's lowest target some power", () => {
    const ramp = { ...shape, from: 0.05, to: 0.5 };

    expect(stepOffset(0, -1, ramp, 200, planned)).toBe(-5);
    expect(stepOffset(-5, -1, ramp, 200, planned)).toBe(-5);
    expect(stepOffset(-5, 1, ramp, 200, planned)).toBe(0);
  });

  it('takes a harder step back in an interval at 0 W, but goes no lower', () => {
    const rest = { ...shape, from: 0, to: 0 };

    expect(stepOffset(0, 1, rest, 200, planned)).toBe(5);
    expect(stepOffset(5, -1, rest, 200, planned)).toBe(0);
    expect(stepOffset(0, -1, rest, 200, planned)).toBe(0);
  });

  it('changes a resistance in steps of 5 %, down to 0 and up to 100', () => {
    const sprint = { ...shape, free: true, resistance: 92 };

    expect(offsetUnit(sprint)).toBe('%');
    expect(offsetUnit(shape)).toBe('W');
    expect(stepOffset(0, 1, sprint, 200, planned)).toBe(5);
    expect(stepOffset(5, 1, sprint, 200, planned)).toBe(10);
    expect(stepOffset(10, 1, sprint, 200, planned)).toBe(10);
    expect(stepOffset(0, -1, { ...sprint, resistance: 3 }, 200, planned)).toBe(-5);
    expect(stepOffset(-5, -1, { ...sprint, resistance: 3 }, 200, planned)).toBe(-5);
  });

  it('does nothing in a free ride', () => {
    expect(stepOffset(0, 1, { ...shape, free: true }, 200, planned)).toBe(0);
  });
});
