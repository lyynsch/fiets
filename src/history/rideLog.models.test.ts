import { describe, expect, it } from 'vitest';
import { CompletedWorkoutDetail, StepAction, StepChange } from './history.models';
import { markerRows, rideLog } from './rideLog.models';

const change = (
  workoutMs: number,
  action: StepAction,
  step = 2,
  stepStartMs = 600_000
): StepChange => ({ workoutMs, step, stepStartMs, action });

const log = (ride: Partial<CompletedWorkoutDetail>) =>
  rideLog({
    workoutMs: 3_000_000,
    stepCount: 8,
    stepChanges: [],
    intensities: [{ atMs: 0, workoutMs: 0, intensity: { kind: 'percent', value: 100 } }],
    pauses: [],
    ...ride,
  } as CompletedWorkoutDetail).map(({ workoutMs, title, detail }) => [workoutMs, title, detail]);

describe('rideLog', () => {
  it('is empty for a ride as planned', () => {
    expect(log({})).toEqual([]);
  });

  it('takes what was done to one interval together', () => {
    const stepChanges = [
      change(750_000, { kind: 'extended', byMs: 30_000 }),
      change(751_000, { kind: 'extended', byMs: 30_000 }),
      change(760_000, { kind: 'powerOffset', watts: 5 }),
      change(762_000, { kind: 'powerOffset', watts: 10 }),
      change(800_000, { kind: 'held' }),
      change(845_000, { kind: 'letGo' }),
      change(850_000, { kind: 'repeated', byMs: 360_000 }),
      change(851_000, { kind: 'repeated', byMs: 360_000 }),
      change(860_000, { kind: 'skipped', leftMs: 130_400 }),
    ];

    expect(log({ stepChanges })).toEqual([
      [
        750_000,
        'Interval 3 of 8',
        '+1:00, held 0:45, +10 W, repeated 2× (+12:00), skipped the last 2:10',
      ],
    ]);
  });

  it('keeps an interval and its repeat apart', () => {
    const stepChanges = [
      change(610_000, { kind: 'extended', byMs: 30_000 }),
      change(1_300_000, { kind: 'extended', byMs: 30_000 }, 2, 1_200_000),
    ];

    expect(log({ stepChanges }).map(([at]) => at)).toEqual([610_000, 1_300_000]);
  });

  it('shows offsets that were ridden, and none that came back to 0 at once', () => {
    const offsets = (...values: [number, number][]) =>
      log({ stepChanges: values.map(([at, watts]) => change(at, { kind: 'powerOffset', watts })) });

    expect(offsets([700_000, -10], [760_000, 0])[0][2]).toBe('−10 W → 0 W');
    expect(offsets([700_000, 5], [702_000, 0])).toEqual([]);
  });

  it('shows ERG off with its resistance, and how long when it came on again', () => {
    const off = change(700_000, { kind: 'ergOff', resistance: 40 });
    const harder = change(720_000, { kind: 'resistanceOffset', percent: 5 });
    const on = change(780_000, { kind: 'ergOn' });

    expect(log({ stepChanges: [off, harder] })[0][2]).toBe('ERG off at 40 %, resistance +5 %');
    expect(log({ stepChanges: [off, on] })[0][2]).toBe('ERG off at 40 % for 1:20');
  });

  it('shows the resistance back at 0 when ERG went off again at the level found', () => {
    const stepChanges = [
      change(700_000, { kind: 'ergOff', resistance: 40 }),
      change(720_000, { kind: 'resistanceOffset', percent: 5 }),
      change(760_000, { kind: 'resistanceOffset', percent: 0 }),
      change(760_000, { kind: 'ergOn' }),
      change(780_000, { kind: 'ergOff', resistance: 45 }),
    ];

    expect(log({ stepChanges })[0][2]).toBe(
      'ERG off at 40 % for 1:00, ERG off at 45 %, resistance +5 % → 0 %'
    );
  });

  it('is at the first change shown, not at one left out before it', () => {
    const skipped = change(1_140_000, { kind: 'skipped', leftMs: 60_000 });
    const tappedBack = [
      change(660_000, { kind: 'powerOffset', watts: 5 }),
      change(662_000, { kind: 'powerOffset', watts: 0 }),
    ];
    const slip = [change(660_000, { kind: 'held' }), change(660_300, { kind: 'letGo' })];
    const entry = [[1_140_000, 'Interval 3 of 8', 'skipped the last 1:00']];

    expect(log({ stepChanges: [...tappedBack, skipped] })).toEqual(entry);
    expect(log({ stepChanges: [...slip, skipped] })).toEqual(entry);
  });

  it('counts a hold the ride ended in, and leaves out one let go at once', () => {
    const held = change(2_940_000, { kind: 'held' });

    expect(log({ stepChanges: [held] })[0][2]).toBe('held 1:00');
    expect(log({ stepChanges: [held, change(2_940_300, { kind: 'letGo' })] })).toEqual([]);
  });

  it('has the intensities ridden and the pauses, in order with the rest', () => {
    const intensity = (workoutMs: number, value: number) => ({
      atMs: workoutMs,
      workoutMs,
      intensity: { kind: 'percent' as const, value },
    });

    expect(
      log({
        stepChanges: [change(700_000, { kind: 'extended', byMs: 30_000 })],
        intensities: [
          intensity(0, 100),
          intensity(1_000, 101),
          intensity(2_000, 104),
          intensity(900_000, 103),
          intensity(901_000, 104),
        ],
        pauses: [
          // Waiting for the first pedalling
          { startMs: 2_000, endMs: 20_000, workoutMs: 2_000 },
          { startMs: 818_000, endMs: 878_000, workoutMs: 800_000 },
        ],
      })
    ).toEqual([
      [2_000, 'Intensity', '104 %'],
      [700_000, 'Interval 3 of 8', '+0:30'],
      [800_000, 'Paused', '1:00'],
    ]);
  });

  it('leaves out the pause the ride was stopped from', () => {
    const pauses = [
      { startMs: 800_000, endMs: 860_000, workoutMs: 800_000 },
      { startMs: 1_860_000, endMs: 1_863_000, workoutMs: 1_800_000 },
    ];

    expect(log({ workoutMs: 1_800_000, pauses })).toEqual([[800_000, 'Paused', '1:00']]);
  });
});

describe('markerRows', () => {
  it('puts close markers in rows of their own and starts again where there is room', () => {
    expect(markerRows([0, 10, 20, 100, 500], 1_000)).toEqual([0, 1, 2, 0, 0]);
  });

  it('covers the one furthest back when every row is full', () => {
    expect(markerRows([0, 10, 20, 30], 1_000)).toEqual([0, 1, 2, 0]);
  });
});
