import { Box, BoxProps, Center, Grid, Text } from '@chakra-ui/react';
import { useMemo } from 'react';
import { formatDuration } from '@/calendar/calendar.models';
import { useColorModeValue } from '@/components/ui/color-mode';
import { placesInWorkout, Points, Skip } from './liveRecording.models';
import { applyIntensity } from './ride/ride.models';
import { SERIES_COLORS } from './seriesColors';
import { WorkoutBlock } from './workoutBlocks.models';
import {
  liveShapes,
  ProfileShape,
  profileShapes,
  shapeOutline,
  zoneColor,
  tokenVar,
} from './workoutProfile.models';
import { Intensity, LiveStep } from './workoutProgress.models';

/** What the ride screen draws over the workout: the ride so far and where it is now */
export interface RideOverlay {
  /** Where the ride is in the workout; what lies before it is dimmed */
  elapsedMs: number;
  /** Applied to every block's power, as the trainer gets it */
  intensity: Intensity;
  /** The intervals with what the rider added to them; null: as in the blocks */
  steps: LiveStep[] | null;
  /** Where the ride jumped ahead; its lines break there */
  skips: Skip[];
  /** W over workout time */
  power: Points<number>;
  /** bpm over workout time, on its own scale at the right; null: no skin contact */
  heartRate: Points<number | null>;
}

interface WorkoutChartProps extends Omit<BoxProps, 'children'> {
  blocks: WorkoutBlock[];
  /** W, what the powers (fractions of FTP) are drawn as; left out, they are drawn as % of FTP */
  ftp?: number;
  /** The top-level block to stand out, the others dimmed; null: none */
  highlighted?: number | null;
  /** Called with the top-level block a shape belongs to, when it is clicked */
  onSelectBlock?: (index: number) => void;
  /** The ride over the blocks, on the ride screen */
  ride?: RideOverlay;
}

/** Never lower than this at the top, as a fraction of FTP, so easy workouts look easy */
const MIN_TOP = 1.2;
/** Time ticks, s: the first that gives no more than `MAX_TIME_TICKS` */
const TIME_STEPS = [30, 60, 120, 300, 600, 900, 1800, 3600, 7200];
const MAX_TIME_TICKS = 8;

/**
 * The workout's target power over time in watts (or % of FTP), with axes: each stretch colored
 * by its zone, a free ride or a resistance drawn grey, FTP as a dashed line. Hovering a stretch tells its power and cadence.
 * With `ride`, the blocks are drawn with its intensity, the ridden part dimmed up to a cursor,
 * with the power and the heart rate over them.
 */
export const WorkoutChart = ({
  blocks,
  ftp,
  highlighted = null,
  onSelectBlock,
  ride,
  ...boxProps
}: WorkoutChartProps) => {
  const mode = useColorModeValue<'light' | 'dark'>('light', 'dark');
  const steps = ride?.steps ?? null;
  const shapes = useMemo(() => liveShapes(profileShapes(blocks), steps), [blocks, steps]);
  const totalMs = shapes.reduce((sum, shape) => sum + shape.durationMs, 0);
  const intensity = ride?.intensity;
  // Everything below is in the chart's unit, which has this many to FTP.
  const atFtp = ftp ?? 100;
  const unit = ftp === undefined ? '%' : 'W';
  const level = (fraction: number) => {
    const planned = Math.round(fraction * atFtp);
    return intensity ? applyIntensity(planned, intensity) : planned;
  };
  const heartRate = useMemo(() => (ride ? heartRateScale(ride.heartRate) : null), [ride]);

  if (totalMs <= 0 || !Number.isFinite(totalMs)) {
    return (
      <Center borderWidth="1px" borderStyle="dashed" borderRadius="l2" {...boxProps}>
        <Text color="fg.muted" textStyle="sm">
          Add a block to see the workout.
        </Text>
      </Center>
    );
  }

  const top = Math.max(
    atFtp * MIN_TOP,
    ...shapes.flatMap((shape) => [level(shape.from), level(shape.to)]),
    ...(ride ? [Math.max(0, ...ride.power.values) * 1.05] : [])
  );
  const levelStep = niceLevelStep(top);
  const levelTicks = Array.from(
    { length: Math.floor(top / levelStep) },
    (_, i) => (i + 1) * levelStep
  );
  const timeStep =
    (TIME_STEPS.find((s) => totalMs / (s * 1000) <= MAX_TIME_TICKS) ?? 14_400) * 1000;
  const timeTicks = Array.from(
    { length: Math.floor(totalMs / timeStep) + 1 },
    (_, i) => i * timeStep
  );
  const y = (value: number) => top - value;
  const elapsedMs = ride ? Math.min(ride.elapsedMs, totalMs) : 0;

  return (
    <Grid
      templateColumns={heartRate ? 'auto 1fr auto' : 'auto 1fr'}
      templateRows="1fr auto"
      columnGap={2}
      rowGap={1}
      role="img"
      aria-label={`Power over time, in ${ftp === undefined ? '% of FTP' : 'watts'}`}
      {...boxProps}>
      {/* The levels, beside the plot */}
      <Box position="relative" minWidth="10" textStyle="xs" color="fg.muted">
        {levelTicks.map((tick) => (
          <Text
            key={tick}
            position="absolute"
            insetEnd={0}
            top={`${(1 - tick / top) * 100}%`}
            transform="translateY(-50%)"
            lineHeight="1">
            {tick} {unit}
          </Text>
        ))}
      </Box>
      <Box position="relative" borderStartWidth="1px" borderBottomWidth="1px" minHeight={0}>
        <svg
          width="100%"
          height="100%"
          viewBox={`0 0 ${totalMs} ${top}`}
          preserveAspectRatio="none"
          style={{ display: 'block', overflow: 'visible' }}>
          {levelTicks.map((tick) => (
            <line
              key={tick}
              x1={0}
              x2={totalMs}
              y1={y(tick)}
              y2={y(tick)}
              stroke="var(--chakra-colors-border-muted)"
              strokeWidth={1}
              vectorEffect="non-scaling-stroke"
            />
          ))}
          {shapes.map((shape, i) => (
            <Shape
              key={i}
              shape={shape}
              level={level}
              unit={unit}
              top={top}
              dimmed={highlighted !== null && shape.block !== highlighted}
              onClick={onSelectBlock && (() => onSelectBlock(shape.block))}
            />
          ))}
          <line
            x1={0}
            x2={totalMs}
            y1={y(atFtp)}
            y2={y(atFtp)}
            stroke="var(--chakra-colors-fg-muted)"
            strokeWidth={1}
            strokeDasharray="4 4"
            vectorEffect="non-scaling-stroke"
          />
          {ride && (
            <>
              <rect
                x={0}
                y={0}
                width={elapsedMs}
                height={top}
                fill="var(--chakra-colors-bg)"
                opacity={0.45}
              />
              {heartRate && (
                <Line
                  d={linePath(ride.heartRate, ride.skips, totalMs, (bpm) =>
                    y(heartRate.toUnit(bpm) * top)
                  )}
                  color={SERIES_COLORS.heartRate[mode]}
                />
              )}
              <Line
                d={linePath(ride.power, ride.skips, totalMs, (w) => y(w))}
                color={SERIES_COLORS.power[mode]}
              />
              <line
                x1={elapsedMs}
                x2={elapsedMs}
                y1={0}
                y2={top}
                stroke="var(--chakra-colors-fg)"
                strokeWidth={2}
                vectorEffect="non-scaling-stroke"
              />
            </>
          )}
        </svg>
        <Text
          position="absolute"
          insetEnd={1}
          top={`${(1 - atFtp / top) * 100}%`}
          transform="translateY(-100%)"
          textStyle="xs"
          color="fg.muted"
          lineHeight="1.4"
          pointerEvents="none">
          {ftp === undefined ? 'FTP' : `FTP ${ftp} W`}
        </Text>
      </Box>
      {heartRate && (
        <Box
          position="relative"
          minWidth="14"
          textStyle="xs"
          style={{ color: SERIES_COLORS.heartRate[mode] }}>
          {heartRate.ticks.map((bpm) => (
            <Text
              key={bpm}
              position="absolute"
              insetStart={0}
              top={`${(1 - heartRate.toUnit(bpm)) * 100}%`}
              transform="translateY(-50%)"
              lineHeight="1"
              whiteSpace="nowrap">
              {bpm} bpm
            </Text>
          ))}
        </Box>
      )}
      {/* The time, below the plot */}
      <Box />
      <Box position="relative" height="4" textStyle="xs" color="fg.muted">
        {timeTicks.map((ms) => (
          <Text
            key={ms}
            position="absolute"
            insetStart={`${(ms / totalMs) * 100}%`}
            transform={ms === 0 ? undefined : 'translateX(-50%)'}
            lineHeight="1"
            whiteSpace="nowrap">
            {formatDuration(ms)}
          </Text>
        ))}
      </Box>
      {heartRate && <Box />}
    </Grid>
  );
};

const Shape = ({
  shape,
  level,
  unit,
  top,
  dimmed,
  onClick,
}: {
  shape: ProfileShape;
  /** A fraction of FTP as drawn, in `unit` */
  level: (fraction: number) => number;
  unit: string;
  top: number;
  dimmed: boolean;
  onClick?: () => void;
}) => {
  const [x0, x1] = [shape.startMs, shape.startMs + shape.durationMs];
  const [from, to] = [level(shape.from), level(shape.to)];
  const outline = shapeOutline(shape)
    .map((point) => `${point.ms},${top - level(point.level)}`)
    .join(' ');
  const color = shape.free
    ? 'var(--chakra-colors-gray-muted)'
    : tokenVar(zoneColor((shape.from + shape.to) / 2));
  const power = shape.free
    ? shape.resistance === null
      ? 'free ride'
      : `resistance ${shape.resistance} %`
    : from === to
      ? `${from} ${unit}`
      : `${from} → ${to} ${unit}`;
  const cadence = shape.cadence === null ? '' : `, ${shape.cadence} rpm`;
  return (
    <polygon
      points={`${x0},${top} ${outline} ${x1},${top}`}
      fill={color}
      opacity={dimmed ? 0.35 : 1}
      stroke="var(--chakra-colors-bg-panel)"
      strokeWidth={0.5}
      vectorEffect="non-scaling-stroke"
      style={{ cursor: onClick ? 'pointer' : undefined, transition: 'opacity 0.15s' }}
      onClick={onClick}>
      <title>
        {`Block ${shape.block + 1}: ${formatDuration(shape.durationMs)}, ${power}${cadence}`}
      </title>
    </polygon>
  );
};

/** A ride's line, with a halo in the background's color so it shows over every zone */
const Line = ({ d, color }: { d: string; color: string }) => (
  <>
    <path
      d={d}
      fill="none"
      stroke="var(--chakra-colors-bg-panel)"
      strokeWidth={5}
      strokeLinejoin="round"
      vectorEffect="non-scaling-stroke"
    />
    <path
      d={d}
      fill="none"
      stroke={color}
      strokeWidth={2.5}
      strokeLinejoin="round"
      vectorEffect="non-scaling-stroke"
    />
  </>
);

/**
 * An SVG path through `points` at their places in the workout up to `totalMs`, `toY` placing a
 * value. A null value (no skin contact) and a skip leave a gap.
 */
const linePath = <T extends number | null>(
  points: Points<T>,
  skips: Skip[],
  totalMs: number,
  toY: (value: number) => number
): string => {
  let path = '';
  let drawing = false;
  placesInWorkout(points, skips).forEach(({ ms: x, afterSkip }, i) => {
    const value = points.values[i];
    if (afterSkip) {
      drawing = false;
    }
    if (value === null || x > totalMs) {
      drawing = false;
      return;
    }
    path += `${drawing ? 'L' : 'M'}${x},${toY(value)} `;
    drawing = true;
  });
  return path;
};

/**
 * The heart rate's scale: 10 bpm around what was measured, mapped onto 0..1 of the plot's
 * height, with a tick every 20 bpm. Null before a heart rate was measured.
 */
const heartRateScale = (points: Points<number | null>) => {
  const values = points.values.filter((bpm): bpm is number => bpm !== null);
  if (values.length === 0) {
    return null;
  }
  const low = Math.floor((Math.min(...values) - 10) / 10) * 10;
  const high = Math.max(low + 40, Math.ceil((Math.max(...values) + 10) / 10) * 10);
  const ticks: number[] = [];
  for (let bpm = Math.ceil(low / 20) * 20; bpm <= high; bpm += 20) {
    ticks.push(bpm);
  }
  return { toUnit: (bpm: number) => (bpm - low) / (high - low), ticks };
};

/** The chart's units between the lines: 25, 50, 100 or 200, for no more than 6 of them */
const niceLevelStep = (top: number): number =>
  [25, 50, 100, 200].find((step) => top / step <= 6) ?? 500;
