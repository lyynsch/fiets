import { HStack, Icon, Text } from '@chakra-ui/react';
import { LuArrowDown, LuArrowUp, LuLock } from 'react-icons/lu';
import { formatDuration } from '@/calendar/calendar.models';
import { ProfileShape } from '../workoutProfile.models';
import { Intensity } from '../workoutProgress.models';
import { BigValue, RideTile, SubValue, TileProgress } from './RideTile';
import {
  CurrentInterval,
  Deviation,
  DeviationLevel,
  formatCountdown,
  intervalWatts,
} from './ride.models';

const DEVIATION_PALETTE: Record<DeviationLevel, string | undefined> = {
  onTarget: 'green',
  near: 'yellow',
  off: 'red',
  none: undefined,
};

const DEVIATION_LABEL: Record<DeviationLevel, string> = {
  onTarget: 'On target',
  near: 'Close to the target',
  off: 'Off the target',
  none: '',
};

/**
 * The power now and the target, tinted by how close the last 3 s were: green, yellow or red,
 * with the difference. No tint without a target to compare with.
 */
export const PowerTile = ({
  powerW,
  targetW,
  targetResistance,
  plannedW,
  deviation,
  paused,
}: {
  powerW: number | null;
  targetW: number | null;
  /** %, where the trainer holds a resistance instead */
  targetResistance: number | null;
  /** W, the interval's power while ERG is off, to aim at */
  plannedW: number | null;
  deviation: Deviation;
  paused: boolean;
}) => (
  <RideTile
    label="Power"
    colorPalette={DEVIATION_PALETTE[deviation.level]}
    aside={
      deviation.differenceW !== null && (
        <HStack
          gap={1}
          color="colorPalette.fg"
          fontWeight="semibold"
          textStyle={{ base: 'lg', lg: 'xl' }}
          fontVariantNumeric="tabular-nums"
          aria-label={`${DEVIATION_LABEL[deviation.level]}: ${deviation.differenceW} W`}>
          {deviation.differenceW !== 0 && (
            <Icon as={deviation.differenceW > 0 ? LuArrowUp : LuArrowDown} />
          )}
          {deviation.differenceW > 0 ? '+' : ''}
          {deviation.differenceW} W
        </HStack>
      )
    }>
    <BigValue value={powerW ?? '–'} unit="W" />
    <SubValue>{paused ? 'Paused' : describeTarget(targetW, targetResistance, plannedW)}</SubValue>
  </RideTile>
);

const describeTarget = (
  targetW: number | null,
  resistance: number | null,
  plannedW: number | null
): string => {
  if (targetW !== null) {
    return `Target ${targetW} W`;
  }
  if (resistance === null) {
    return 'Free ride';
  }
  return plannedW === null
    ? `Resistance ${resistance} %`
    : `Resistance ${resistance} % · plan ${plannedW} W`;
};

/**
 * The time left in the interval being ridden, counting down to 0 (or standing still while the
 * rider holds it), and the one after it
 */
export const IntervalTile = ({
  interval,
  ftp,
  intensity,
  held,
}: {
  interval: CurrentInterval | null;
  ftp: number;
  intensity: Intensity;
  held: boolean;
}) => (
  <RideTile
    label="Interval"
    aside={
      held && (
        <HStack gap={1} fontWeight="semibold" fontSize="lg" lineHeight="1" color="blue.fg">
          <Icon as={LuLock} /> Held
        </HStack>
      )
    }>
    <BigValue value={interval ? formatCountdown(interval.remainingMs) : '–'} />
    {interval && (
      <>
        <SubValue>of {formatDuration(interval.shape.durationMs)}</SubValue>
        <TileProgress
          fraction={1 - interval.remainingMs / Math.max(1, interval.shape.durationMs)}
        />
        <Text textStyle="sm" color="fg.muted">
          {interval.next ? `Next: ${describe(interval.next, ftp, intensity)}` : 'Last interval'}
        </Text>
      </>
    )}
  </RideTile>
);

/** "2:00 at 150 W", "0:15 at resistance 60 %", "1:00 free ride" */
const describe = (shape: ProfileShape, ftp: number, intensity: Intensity): string => {
  const watts = intervalWatts(shape, ftp, intensity);
  const duration = formatDuration(shape.durationMs);
  if (shape.resistance !== null) {
    return `${duration} at resistance ${shape.resistance} %`;
  }
  return watts === null ? `${duration} free ride` : `${duration} at ${watts} W`;
};

/** The time left in the workout, counting down to 0 */
export const TotalTile = ({ remainingMs, totalMs }: { remainingMs: number; totalMs: number }) => (
  <RideTile label="Total">
    <BigValue value={formatCountdown(remainingMs)} />
    <SubValue>of {formatDuration(totalMs)}</SubValue>
    <TileProgress fraction={1 - remainingMs / Math.max(1, totalMs)} />
  </RideTile>
);

/**
 * A measurement with its target, if the workout has one. The target's line stays empty without
 * one, so the tiles and the chart below don't move as intervals with a target come and go.
 */
export const MetricTile = ({
  label,
  value,
  unit,
  target,
}: {
  label: string;
  value: number | null;
  unit: string;
  target?: string | null;
}) => (
  <RideTile label={label}>
    <BigValue value={value ?? '–'} unit={unit} />
    <SubValue>{target ?? '\u00A0'}</SubValue>
  </RideTile>
);
