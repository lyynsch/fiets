import { SimpleGrid, Stat } from '@chakra-ui/react';
import { formatDuration } from '@/calendar/calendar.models';
import { CompletedWorkoutDetail, RideStats } from './history.models';

/**
 * A ride's numbers: its time, pauses and FTP, then the stats the devices sent. The calendar's
 * ride details and the summary after a ride show them alike.
 */
export const RideStatsGrid = ({ ride }: { ride: CompletedWorkoutDetail }) => (
  <SimpleGrid columns={{ base: 2, md: 3 }} gap={4}>
    <StatItem label="Time" value={formatDuration(ride.workoutMs)} />
    <StatItem label="Paused" value={formatDuration(ride.pausedMs)} />
    <StatItem label="FTP" value={ride.ftp} unit="W" />
    {statItems(ride.stats).map((item) => (
      <StatItem key={item.label} {...item} />
    ))}
  </SimpleGrid>
);

interface StatItemProps {
  label: string;
  value: string | number;
  unit?: string;
}

const StatItem = ({ label, value, unit }: StatItemProps) => (
  <Stat.Root size="sm">
    <Stat.Label>{label}</Stat.Label>
    <Stat.ValueText>
      {value}
      {unit && <Stat.ValueUnit>{unit}</Stat.ValueUnit>}
    </Stat.ValueText>
  </Stat.Root>
);

/** The stats the devices sent */
const statItems = (stats: RideStats): StatItemProps[] => {
  const round = (value: number, digits = 0) => value.toFixed(digits);
  const items: (StatItemProps | false)[] = [
    stats.distanceM !== null && {
      label: 'Distance',
      value: (stats.distanceM / 1000).toFixed(1),
      unit: 'km',
    },
    stats.averagePowerW !== null && {
      label: 'Avg power',
      value: round(stats.averagePowerW),
      unit: 'W',
    },
    stats.normalizedPowerW !== null && {
      label: 'Normalized power',
      value: round(stats.normalizedPowerW),
      unit: 'W',
    },
    stats.maxPowerW !== null && { label: 'Max power', value: stats.maxPowerW, unit: 'W' },
    stats.intensityFactor !== null && {
      label: 'Intensity factor',
      value: round(stats.intensityFactor, 2),
    },
    stats.trainingStressScore !== null && {
      label: 'TSS',
      value: round(stats.trainingStressScore),
    },
    stats.workKj !== null && { label: 'Work', value: round(stats.workKj), unit: 'kJ' },
    stats.averageHeartRateBpm !== null && {
      label: 'Avg heart rate',
      value: round(stats.averageHeartRateBpm),
      unit: 'bpm',
    },
    stats.maxHeartRateBpm !== null && {
      label: 'Max heart rate',
      value: stats.maxHeartRateBpm,
      unit: 'bpm',
    },
    stats.averageCadenceRpm !== null && {
      label: 'Avg cadence',
      value: round(stats.averageCadenceRpm),
      unit: 'rpm',
    },
  ];
  return items.filter((item): item is StatItemProps => item !== false);
};
