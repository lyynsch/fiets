import { Box, BoxProps, Center, Grid, Text } from '@chakra-ui/react';
import { useMemo } from 'react';
import { formatDuration } from '@/calendar/calendar.models';
import { WorkoutBlock } from './workoutBlocks.models';
import { ProfileShape, profileShapes, zoneColor, tokenVar } from './workoutProfile.models';

interface WorkoutChartProps extends Omit<BoxProps, 'children'> {
  blocks: WorkoutBlock[];
  /** W, what the powers (fractions of FTP) are drawn as */
  ftp: number;
  /** The top-level block to stand out, the others dimmed; null: none */
  highlighted?: number | null;
  /** Called with the top-level block a shape belongs to, when it is clicked */
  onSelectBlock?: (index: number) => void;
}

/** Never lower than this at the top, as a fraction of FTP, so easy workouts look easy */
const MIN_TOP = 1.2;
/** Time ticks, s: the first that gives no more than `MAX_TIME_TICKS` */
const TIME_STEPS = [30, 60, 120, 300, 600, 900, 1800, 3600, 7200];
const MAX_TIME_TICKS = 8;

/**
 * The workout's target power in watts over time, with axes: each stretch colored by its zone,
 * a free ride drawn grey, FTP as a dashed line. Hovering a stretch tells its power and cadence.
 */
export const WorkoutChart = ({
  blocks,
  ftp,
  highlighted = null,
  onSelectBlock,
  ...boxProps
}: WorkoutChartProps) => {
  const shapes = useMemo(() => profileShapes(blocks), [blocks]);
  const totalMs = shapes.reduce((sum, shape) => sum + shape.durationMs, 0);

  if (totalMs <= 0 || !Number.isFinite(totalMs)) {
    return (
      <Center borderWidth="1px" borderStyle="dashed" borderRadius="l2" {...boxProps}>
        <Text color="fg.muted" textStyle="sm">
          Add a block to see the workout.
        </Text>
      </Center>
    );
  }

  const topW = ftp * Math.max(MIN_TOP, ...shapes.flatMap((shape) => [shape.from, shape.to]));
  const wattStep = niceWattStep(topW);
  const wattTicks = Array.from(
    { length: Math.floor(topW / wattStep) },
    (_, i) => (i + 1) * wattStep
  );
  const timeStep =
    (TIME_STEPS.find((s) => totalMs / (s * 1000) <= MAX_TIME_TICKS) ?? 14_400) * 1000;
  const timeTicks = Array.from(
    { length: Math.floor(totalMs / timeStep) + 1 },
    (_, i) => i * timeStep
  );
  const y = (watts: number) => topW - watts;

  return (
    <Grid
      templateColumns="auto 1fr"
      templateRows="1fr auto"
      columnGap={2}
      rowGap={1}
      role="img"
      aria-label="Power over time, in watts"
      {...boxProps}>
      {/* The watts, beside the plot */}
      <Box position="relative" minWidth="10" textStyle="xs" color="fg.muted">
        {wattTicks.map((watts) => (
          <Text
            key={watts}
            position="absolute"
            insetEnd={0}
            top={`${(1 - watts / topW) * 100}%`}
            transform="translateY(-50%)"
            lineHeight="1">
            {watts} W
          </Text>
        ))}
      </Box>
      <Box position="relative" borderStartWidth="1px" borderBottomWidth="1px" minHeight={0}>
        <svg
          width="100%"
          height="100%"
          viewBox={`0 0 ${totalMs} ${topW}`}
          preserveAspectRatio="none"
          style={{ display: 'block', overflow: 'visible' }}>
          {wattTicks.map((watts) => (
            <line
              key={watts}
              x1={0}
              x2={totalMs}
              y1={y(watts)}
              y2={y(watts)}
              stroke="var(--chakra-colors-border-muted)"
              strokeWidth={1}
              vectorEffect="non-scaling-stroke"
            />
          ))}
          {shapes.map((shape, i) => (
            <Shape
              key={i}
              shape={shape}
              ftp={ftp}
              top={topW}
              dimmed={highlighted !== null && shape.block !== highlighted}
              onClick={onSelectBlock && (() => onSelectBlock(shape.block))}
            />
          ))}
          <line
            x1={0}
            x2={totalMs}
            y1={y(ftp)}
            y2={y(ftp)}
            stroke="var(--chakra-colors-fg-muted)"
            strokeWidth={1}
            strokeDasharray="4 4"
            vectorEffect="non-scaling-stroke"
          />
        </svg>
        <Text
          position="absolute"
          insetEnd={1}
          top={`${(1 - ftp / topW) * 100}%`}
          transform="translateY(-100%)"
          textStyle="xs"
          color="fg.muted"
          lineHeight="1.4"
          pointerEvents="none">
          FTP {ftp} W
        </Text>
      </Box>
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
    </Grid>
  );
};

const Shape = ({
  shape,
  ftp,
  top,
  dimmed,
  onClick,
}: {
  shape: ProfileShape;
  ftp: number;
  top: number;
  dimmed: boolean;
  onClick?: () => void;
}) => {
  const [x0, x1] = [shape.startMs, shape.startMs + shape.durationMs];
  const [from, to] = [Math.round(shape.from * ftp), Math.round(shape.to * ftp)];
  const color = shape.free
    ? 'var(--chakra-colors-gray-muted)'
    : tokenVar(zoneColor((shape.from + shape.to) / 2));
  const power = shape.free ? 'free ride' : from === to ? `${from} W` : `${from} → ${to} W`;
  const cadence = shape.cadence === null ? '' : `, ${shape.cadence} rpm`;
  return (
    <polygon
      points={`${x0},${top} ${x0},${top - from} ${x1},${top - to} ${x1},${top}`}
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

/** W between the lines: 25, 50, 100 or 200, for no more than 6 of them */
const niceWattStep = (topW: number): number =>
  [25, 50, 100, 200].find((step) => topW / step <= 6) ?? 500;
