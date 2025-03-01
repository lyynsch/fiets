import { Flex, Heading, StatGroup, Stat, StatLabel, StatNumber } from '@chakra-ui/react';
import {
  WorkoutBlock,
  isSteadyStateBlock,
  isRampBlock,
  isIntervalBlock,
  isFreeRideBlock,
} from './workoutBlocks.models';

const BlockStats = ({ title, stats }: { title: string; stats: Record<string, number> }) => {
  const mappedStats = Object.entries(stats).map(([label, value]) => (
    <Stat size="sm">
      <StatLabel>{label}</StatLabel>
      <StatNumber>{value}</StatNumber>
    </Stat>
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
