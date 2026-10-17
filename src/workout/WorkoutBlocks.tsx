import { Flex, Heading, StatGroup, Stat } from '@chakra-ui/react';
import {
  WorkoutBlock,
  isSteadyStateBlock,
  isRampBlock,
  isIntervalBlock,
  isFreeRideBlock,
} from './workoutBlocks.models';

const BlockStats = ({ title, stats }: { title: string; stats: Record<string, number> }) => {
  const mappedStats = Object.entries(stats).map(([label, value]) => (
    <Stat.Root key={label} size="sm">
      <Stat.Label>{label}</Stat.Label>
      <Stat.ValueText>{value}</Stat.ValueText>
    </Stat.Root>
  ));
  return (
    <Flex>
      <Heading size="sm">{title}</Heading>
      <StatGroup>{mappedStats}</StatGroup>
    </Flex>
  );
};

export const Block = ({ block }: { block: WorkoutBlock }) => {
  let title = 'Unknown';
  if (isSteadyStateBlock(block)) {
    title = 'Steady state';
  } else if (isRampBlock(block)) {
    title = 'Ramp';
  } else if (isIntervalBlock(block)) {
    title = 'Interval';
  } else if (isFreeRideBlock(block)) {
    title = 'Free Ride';
  }

  return <BlockStats title={title} stats={block} />;
};
