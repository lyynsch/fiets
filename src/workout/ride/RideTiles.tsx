import { Flex, HStack, Icon, IconButton, Text, Button } from '@chakra-ui/react';
import { LuArrowDown, LuArrowUp, LuMinus, LuPlus } from 'react-icons/lu';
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
  MAX_PERCENT,
  MIN_PERCENT,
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
  deviation,
  paused,
}: {
  powerW: number | null;
  targetW: number | null;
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
    <SubValue>
      {paused ? 'Paused' : targetW === null ? 'Free ride' : `Target ${targetW} W`}
    </SubValue>
  </RideTile>
);

/** The time left in the interval being ridden, counting down to 0, and the one after it */
export const IntervalTile = ({
  interval,
  ftp,
  intensity,
}: {
  interval: CurrentInterval | null;
  ftp: number;
  intensity: Intensity;
}) => (
  <RideTile label="Interval">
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

/** "2:00 at 150 W", "1:00 free ride" */
const describe = (shape: ProfileShape, ftp: number, intensity: Intensity): string => {
  const watts = intervalWatts(shape, ftp, intensity);
  const duration = formatDuration(shape.durationMs);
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

/** A measurement with its target, if the workout has one */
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
    {target && <SubValue>{target}</SubValue>}
  </RideTile>
);

/**
 * Makes the workout harder or easier by 1 % of every target per tap. The buttons are big, to
 * hit from the bike; ↑ and ↓ do the same.
 */
export const IntensityTile = ({
  percent,
  onStep,
  onReset,
}: {
  percent: number;
  onStep: (steps: number) => void;
  onReset: () => void;
}) => (
  <RideTile label="Intensity">
    <Flex alignItems="center" justifyContent="space-between" gap={3}>
      <IconButton
        aria-label="Easier by 1 %"
        size="2xl"
        variant="subtle"
        onClick={() => onStep(-1)}
        disabled={percent <= MIN_PERCENT}>
        <LuMinus />
      </IconButton>
      <BigValue value={percent} unit="%" />
      <IconButton
        aria-label="Harder by 1 %"
        size="2xl"
        variant="subtle"
        onClick={() => onStep(1)}
        disabled={percent >= MAX_PERCENT}>
        <LuPlus />
      </IconButton>
    </Flex>
    <Button
      size="xs"
      variant="ghost"
      alignSelf="center"
      onClick={onReset}
      visibility={percent === 100 ? 'hidden' : undefined}>
      Reset to 100 %
    </Button>
  </RideTile>
);
