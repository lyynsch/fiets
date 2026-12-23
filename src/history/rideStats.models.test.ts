import { describe, expect, it } from 'vitest';
import { CompletedWorkoutDetail, RideStats } from './history.models';
import { rideStatGroups } from './rideStats.models';

const emptySeries = () => ({ tMs: [], workoutMs: [], values: [] });

const NO_STATS: RideStats = {
  distanceM: null,
  averagePowerW: null,
  maxPowerW: null,
  normalizedPowerW: null,
  intensityFactor: null,
  trainingStressScore: null,
  workKj: null,
  averageHeartRateBpm: null,
  maxHeartRateBpm: null,
  averageCadenceRpm: null,
};

const ride = (stats: Partial<RideStats> = {}): CompletedWorkoutDetail => ({
  id: 1,
  workoutName: 'Sweet Spot',
  startedAt: 0,
  endedAt: 3_000_000,
  end: 'finished',
  elapsedMs: 2_640_000,
  pausedMs: 60_000,
  workoutMs: 2_580_000,
  workoutId: 1,
  plannedWorkoutId: null,
  upload: null,
  perceivedEffort: null,
  recordedHere: true,
  ftp: 250,
  stats: { ...NO_STATS, ...stats },
  pauses: [],
  intensities: [],
  stepChanges: [],
  stepCount: 1,
  series: {
    power: emptySeries(),
    cadence: emptySeries(),
    speed: emptySeries(),
    distance: emptySeries(),
    heartRate: emptySeries(),
    targetPower: emptySeries(),
  },
});

describe('rideStatGroups', () => {
  it('groups every stat a ride has', () => {
    const groups = rideStatGroups(
      ride({
        distanceM: 21_400,
        averagePowerW: 201.4,
        maxPowerW: 312,
        normalizedPowerW: 214.8,
        intensityFactor: 0.859,
        trainingStressScore: 52.3,
        workKj: 279.6,
        averageHeartRateBpm: 138.2,
        maxHeartRateBpm: 163,
        averageCadenceRpm: 88.4,
      })
    );
    expect(
      groups.map((g) => [g.id, g.items.map((i) => `${i.label} ${i.value}${i.unit ?? ''}`)])
    ).toEqual([
      ['overview', ['Time 43:00', 'Distance 21.4km', 'Work 280kJ', 'Paused 1:00']],
      ['power', ['Average 201W', 'Normalized 215W', 'Max 312W']],
      ['load', ['TSS 52', 'Intensity factor 0.86', 'FTP 250W']],
      ['heartRate', ['Average 138bpm', 'Max 163bpm']],
      ['cadence', ['Average 88rpm']],
    ]);
  });

  it('leaves out what the devices did not send, and groups left empty', () => {
    const groups = rideStatGroups(ride({ averagePowerW: 180 }));
    expect(groups.map((g) => [g.id, g.items.map((i) => i.label)])).toEqual([
      ['overview', ['Time', 'Paused']],
      ['power', ['Average']],
      ['load', ['FTP']],
    ]);
  });
});
