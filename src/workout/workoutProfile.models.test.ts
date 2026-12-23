import { describe, expect, it } from 'vitest';
import { WorkoutBlock } from './workoutBlocks.models';
import { liveShapes, profileShapes, shapeOutline } from './workoutProfile.models';

const ramp: WorkoutBlock = {
  type: 'ramp',
  duration: 100_000,
  powerLow: 0.5,
  powerHigh: 1,
  cadence: null,
};
const steady: WorkoutBlock = { type: 'steadyState', duration: 60_000, power: 0.6, cadence: 90 };

describe('liveShapes', () => {
  const planned = profileShapes([ramp, steady]);

  it('is the plan while nothing was added', () => {
    expect(liveShapes(planned, null)).toBe(planned);
  });

  it('has the added time and the repeats, each as its planned interval', () => {
    const added = [{ atMs: 10_000, durationMs: 30_000 }];
    const shapes = liveShapes(planned, [
      { planned: 0, startMs: 0, durationMs: 130_000, added },
      { planned: 0, startMs: 130_000, durationMs: 100_000, added: [] },
      { planned: 1, startMs: 230_000, durationMs: 60_000, added: [] },
    ]);

    expect(shapes.map((s) => [s.startMs, s.durationMs, s.from, s.to])).toEqual([
      [0, 130_000, 0.5, 1],
      [130_000, 100_000, 0.5, 1],
      [230_000, 60_000, 0.6, 0.6],
    ]);
    expect(shapes[0].added).toEqual(added);
    expect(shapes[2].cadence).toBe(90);
  });

  it('leaves out an interval the workout has not (not loaded yet)', () => {
    expect(liveShapes([], [{ planned: 0, startMs: 0, durationMs: 1, added: [] }])).toEqual([]);
  });
});

describe('shapeOutline', () => {
  const [shape] = profileShapes([ramp]);

  it('is a line from the start to the end', () => {
    expect(shapeOutline(shape)).toEqual([
      { ms: 0, level: 0.5 },
      { ms: 100_000, level: 1 },
    ]);
  });

  it('stays level for each added time and goes on with the ramp after it', () => {
    const added = [
      { atMs: 20_000, durationMs: 30_000 },
      { atMs: 90_000, durationMs: 10_000 },
    ];

    const outline = shapeOutline({ ...shape, startMs: 5_000, durationMs: 140_000, added });

    expect(outline.map(({ ms, level }) => [ms, Math.round(level * 1000) / 1000])).toEqual([
      [5_000, 0.5],
      [25_000, 0.6],
      [55_000, 0.6],
      [95_000, 0.8],
      [105_000, 0.8],
      [145_000, 1],
    ]);
  });
});
