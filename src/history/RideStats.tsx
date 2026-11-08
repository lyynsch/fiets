import { Box, Flex, Grid, Stat, Text } from '@chakra-ui/react';
import { ReactNode } from 'react';
import { LuActivity, LuGauge, LuHeartPulse, LuRotateCw, LuZap } from 'react-icons/lu';
import { useColorModeValue } from '@/components/ui/color-mode';
import { SERIES_COLORS } from '@/workout/seriesColors';
import { CompletedWorkoutDetail } from './history.models';
import { RideStatGroup, RideStatGroupId, rideStatGroups } from './rideStats.models';

const ICONS: Record<RideStatGroupId, ReactNode> = {
  overview: <LuActivity />,
  power: <LuZap />,
  load: <LuGauge />,
  heartRate: <LuHeartPulse />,
  cadence: <LuRotateCw />,
};

/**
 * A ride's numbers in groups (the ride, power, training load, heart rate, cadence), each a card
 * with its stats side by side between dividers. The calendar's ride details and the summary
 * after a ride show them alike.
 */
export const RideStatsGrid = ({ ride }: { ride: CompletedWorkoutDetail }) => {
  const mode = useColorModeValue<'light' | 'dark'>('light', 'dark');
  // Power and heart rate in the colors the chart below draws them in
  const iconColor: Partial<Record<RideStatGroupId, string>> = {
    power: SERIES_COLORS.power[mode],
    heartRate: SERIES_COLORS.heartRate[mode],
  };
  return (
    <Grid templateColumns={{ base: '1fr', md: 'repeat(2, 1fr)' }} gap={4}>
      {rideStatGroups(ride).map((group) => (
        <StatGroupCard
          key={group.id}
          group={group}
          iconColor={iconColor[group.id]}
          wide={group.id === 'overview'}
        />
      ))}
    </Grid>
  );
};

interface StatGroupCardProps {
  group: RideStatGroup;
  iconColor?: string;
  /** Across the whole grid */
  wide: boolean;
}

const StatGroupCard = ({ group, iconColor, wide }: StatGroupCardProps) => {
  const count = group.items.length;
  // Two to a row in a narrow window, all in one row once there is room
  const narrowColumns = Math.min(count, 2);
  return (
    <Flex
      direction="column"
      gridColumn={wide ? '1 / -1' : undefined}
      borderWidth="1px"
      borderRadius="l3"
      bg="bg.panel"
      overflow="hidden">
      <Flex
        alignItems="center"
        gap={2}
        paddingX={4}
        paddingY={2}
        bg="bg.subtle"
        borderBottomWidth="1px">
        <Box color={iconColor ?? 'fg.muted'} fontSize="md">
          {ICONS[group.id]}
        </Box>
        <Text
          textStyle="xs"
          fontWeight="semibold"
          letterSpacing="wider"
          textTransform="uppercase"
          color="fg.muted">
          {group.title}
        </Text>
      </Flex>
      <Grid
        flex="1"
        templateColumns={{
          base: `repeat(${narrowColumns}, 1fr)`,
          sm: `repeat(${count}, 1fr)`,
        }}>
        {group.items.map((item, i) => (
          <Stat.Root
            key={item.label}
            size="md"
            paddingX={4}
            paddingY={3}
            borderColor="border.muted"
            borderStartWidth={{
              base: i % narrowColumns === 0 ? 0 : '1px',
              sm: i === 0 ? 0 : '1px',
            }}
            borderTopWidth={{ base: i >= narrowColumns ? '1px' : 0, sm: 0 }}>
            <Stat.Label>{item.label}</Stat.Label>
            <Stat.ValueText fontVariantNumeric="tabular-nums">
              {item.value}
              {item.unit && <Stat.ValueUnit>{item.unit}</Stat.ValueUnit>}
            </Stat.ValueText>
          </Stat.Root>
        ))}
      </Grid>
    </Flex>
  );
};
