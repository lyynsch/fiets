import { describe, expect, it } from 'vitest';
import { applyUpdate, LiveRecording, placesInWorkout, Points } from './liveRecording.models';

const points = <T>(): Points<T> => ({ tMs: [], workoutMs: [], values: [] });

const recording: LiveRecording = {
  recordingId: 'r',
  lastSeq: 4,
  workoutName: 'W',
  startedAt: 0,
  ftp: 200,
  pauses: [],
  intensities: [],
  skips: [],
  series: {
    power: points(),
    cadence: points(),
    speed: points(),
    distance: points(),
    heartRate: points(),
    targetPower: points(),
  },
};

describe('applyUpdate', () => {
  it('keeps a skip with the time ridden until then', () => {
    const applied = applyUpdate(recording, {
      recordingId: 'r',
      seq: 5,
      tMs: 12_000,
      workoutMs: 10_000,
      event: { kind: 'skipped', toMs: 60_000 },
    });

    expect(applied).toMatchObject({
      lastSeq: 5,
      skips: [{ atMs: 12_000, workoutMs: 10_000, toMs: 60_000 }],
    });
  });
});

describe('placesInWorkout', () => {
  const ridden = {
    tMs: [0, 1_000, 2_000, 3_000, 4_000],
    workoutMs: [0, 1_000, 2_000, 3_000, 4_000],
    values: [1, 2, 3, 4, 5],
  };

  it('is the time ridden without a skip', () => {
    expect(placesInWorkout(ridden, []).map((p) => p.ms)).toEqual(ridden.workoutMs);
  });

  it('goes on at each skip, with a break in the line', () => {
    const places = placesInWorkout(ridden, [
      { atMs: 1_500, workoutMs: 1_500, toMs: 60_000 },
      { atMs: 3_000, workoutMs: 3_000, toMs: 90_000 },
    ]);

    expect(places.map((p) => p.ms)).toEqual([0, 1_000, 60_500, 90_000, 91_000]);
    expect(places.map((p) => p.afterSkip)).toEqual([false, false, true, true, false]);
  });

  it('counts two skips between two points once each', () => {
    const places = placesInWorkout(ridden, [
      { atMs: 1_200, workoutMs: 1_200, toMs: 60_000 },
      { atMs: 1_400, workoutMs: 1_400, toMs: 90_000 },
    ]);

    expect(places[2]).toEqual({ ms: 90_600, afterSkip: true });
  });
});
