import { formatDuration } from '@/calendar/calendar.models';
import { CompletedWorkoutDetail } from './history.models';

export type RideStatGroupId = 'overview' | 'power' | 'load' | 'heartRate' | 'cadence';

export interface RideStatItem {
  label: string;
  value: string;
  unit?: string;
}

/** Stats that belong together, each with a title */
export interface RideStatGroup {
  id: RideStatGroupId;
  title: string;
  items: RideStatItem[];
}

const round = (value: number, digits = 0): string => value.toFixed(digits);

/**
 * A ride's numbers, grouped: the ride itself, power, training load, heart rate and cadence. A
 * stat the devices didn't send is left out, and a group left without any.
 */
export const rideStatGroups = (ride: CompletedWorkoutDetail): RideStatGroup[] => {
  const { stats } = ride;
  const item = (
    label: string,
    value: number | null,
    format: (value: number) => string,
    unit?: string
  ): RideStatItem | null => (value === null ? null : { label, value: format(value), unit });

  const groups: { id: RideStatGroupId; title: string; items: (RideStatItem | null)[] }[] = [
    {
      id: 'overview',
      title: 'Ride',
      items: [
        { label: 'Time', value: formatDuration(ride.workoutMs) },
        item('Distance', stats.distanceM, (m) => (m / 1000).toFixed(1), 'km'),
        item('Work', stats.workKj, (kj) => round(kj), 'kJ'),
        { label: 'Paused', value: formatDuration(ride.pausedMs) },
      ],
    },
    {
      id: 'power',
      title: 'Power',
      items: [
        item('Average', stats.averagePowerW, (w) => round(w), 'W'),
        item('Normalized', stats.normalizedPowerW, (w) => round(w), 'W'),
        item('Max', stats.maxPowerW, (w) => round(w), 'W'),
      ],
    },
    {
      id: 'load',
      title: 'Training load',
      items: [
        item('TSS', stats.trainingStressScore, (tss) => round(tss)),
        item('Intensity factor', stats.intensityFactor, (f) => round(f, 2)),
        { label: 'FTP', value: String(ride.ftp), unit: 'W' },
      ],
    },
    {
      id: 'heartRate',
      title: 'Heart rate',
      items: [
        item('Average', stats.averageHeartRateBpm, (bpm) => round(bpm), 'bpm'),
        item('Max', stats.maxHeartRateBpm, (bpm) => round(bpm), 'bpm'),
      ],
    },
    {
      id: 'cadence',
      title: 'Cadence',
      items: [item('Average', stats.averageCadenceRpm, (rpm) => round(rpm), 'rpm')],
    },
  ];
  return groups
    .map((group) => ({
      ...group,
      items: group.items.filter((i): i is RideStatItem => i !== null),
    }))
    .filter((group) => group.items.length > 0);
};
