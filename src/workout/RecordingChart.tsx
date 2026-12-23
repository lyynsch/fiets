import { Box, Flex, Heading } from '@chakra-ui/react';
import { useMemo } from 'react';
import {
  CartesianGrid,
  Legend,
  Line,
  LineChart,
  ReferenceLine,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts';
import { useColorModeValue } from '@/components/ui/color-mode';
import { markerRows } from '@/history/rideLog.models';
import { formatWorkoutTime, Points, Series } from './liveRecording.models';
import { SERIES_COLORS } from './seriesColors';

const SERIES = SERIES_COLORS;
const MUTED_INK = 'var(--chakra-colors-fg-muted)';
const GRID = 'var(--chakra-colors-border-muted)';

interface Point {
  /** workout time, ms */
  x: number;
  y: number | null;
}

const toPoints = <T extends number | null>(points: Points<T>): Point[] =>
  points.workoutMs.map((x, i) => ({ x, y: points.values[i] }));

/** Something that happened during the ride, numbered from 1 in the order given */
export interface ChartMarker {
  /** The time ridden */
  workoutMs: number;
  /** What a hover tells */
  label: string;
}

const NO_MARKERS: ChartMarker[] = [];
/** px */
const MARKER_ROW_HEIGHT = 18;

/**
 * A recording's series over workout time (pauses left out): the power with the target the
 * workout set, and the heart rate below it, each on its own axis. The live recording and a
 * completed workout share it. `markers`, in order, are numbered lines through the power.
 */
export const RecordingChart = ({
  series,
  markers = NO_MARKERS,
}: {
  series: Series;
  markers?: ChartMarker[];
}) => {
  const mode = useColorModeValue<'light' | 'dark'>('light', 'dark');
  const { power, targetPower, heartRate, end } = useMemo(() => {
    const end = Math.max(
      0,
      ...[series.power, series.heartRate, series.targetPower].map(
        (points) => points.workoutMs[points.workoutMs.length - 1] ?? 0
      )
    );
    // A target holds until the next one, so it reaches up to the last point.
    const targets = toPoints(series.targetPower);
    const last = targets[targets.length - 1];
    if (last && last.x < end) {
      targets.push({ x: end, y: last.y });
    }
    return {
      power: toPoints(series.power),
      targetPower: targets,
      heartRate: toPoints(series.heartRate),
      end,
    };
  }, [series]);

  const rangeMs = Math.max(end, 60_000);
  const rows = markerRows(
    markers.map((marker) => marker.workoutMs),
    rangeMs
  );
  const markersHeight = markers.length > 0 ? (Math.max(...rows) + 1) * MARKER_ROW_HEIGHT : 0;

  const xAxis = (
    <XAxis
      dataKey="x"
      type="number"
      domain={[0, rangeMs]}
      tickFormatter={formatWorkoutTime}
      stroke={MUTED_INK}
      tick={{ fill: MUTED_INK, fontSize: 12 }}
    />
  );
  const tooltip = (unit: string) => (
    <Tooltip
      labelFormatter={(x) => formatWorkoutTime(Number(x))}
      formatter={(value) => (value === null ? '–' : `${value} ${unit}`)}
    />
  );

  return (
    <Flex direction="column" rowGap={6}>
      <Box>
        <Heading size="sm">Power (W)</Heading>
        <ResponsiveContainer width="100%" height={220 + markersHeight}>
          <LineChart margin={{ top: 8 + markersHeight, right: 16, bottom: 0, left: 0 }}>
            <CartesianGrid stroke={GRID} vertical={false} />
            {xAxis}
            <YAxis stroke={MUTED_INK} tick={{ fill: MUTED_INK, fontSize: 12 }} width={40} />
            {tooltip('W')}
            <Legend />
            <Line
              data={targetPower}
              dataKey="y"
              name="Target"
              type="stepAfter"
              stroke={SERIES.targetPower[mode]}
              strokeWidth={2}
              dot={false}
              isAnimationActive={false}
            />
            <Line
              data={power}
              dataKey="y"
              name="Power"
              type="linear"
              stroke={SERIES.power[mode]}
              strokeWidth={2}
              dot={false}
              isAnimationActive={false}
            />
            {markers.map(({ workoutMs, label }, i) => (
              <ReferenceLine
                key={i}
                x={workoutMs}
                stroke={MUTED_INK}
                strokeDasharray="3 3"
                label={({ viewBox }) => (
                  <Marker
                    number={i + 1}
                    label={label}
                    x={viewBox.x}
                    y={viewBox.y - 4 - (rows[i] + 0.5) * MARKER_ROW_HEIGHT}
                  />
                )}
              />
            ))}
          </LineChart>
        </ResponsiveContainer>
      </Box>
      {heartRate.length > 0 && (
        <Box>
          <Heading size="sm">Heart rate (bpm)</Heading>
          <ResponsiveContainer width="100%" height={160}>
            <LineChart margin={{ top: 8, right: 16, bottom: 0, left: 0 }}>
              <CartesianGrid stroke={GRID} vertical={false} />
              {xAxis}
              <YAxis
                stroke={MUTED_INK}
                tick={{ fill: MUTED_INK, fontSize: 12 }}
                width={40}
                domain={['dataMin - 10', 'dataMax + 10']}
              />
              {tooltip('bpm')}
              <Line
                data={heartRate}
                dataKey="y"
                name="Heart rate"
                type="linear"
                stroke={SERIES.heartRate[mode]}
                strokeWidth={2}
                dot={false}
                isAnimationActive={false}
              />
            </LineChart>
          </ResponsiveContainer>
        </Box>
      )}
    </Flex>
  );
};

/** A marker's number above the plot, in a pill wide enough for it */
const Marker = ({
  number,
  label,
  x,
  y,
}: {
  number: number;
  label: string;
  x: number;
  y: number;
}) => (
  <g>
    <title>{label}</title>
    <rect
      x={x - (number > 9 ? 10 : 8)}
      y={y - 8}
      width={number > 9 ? 20 : 16}
      height={16}
      rx={8}
      fill="var(--chakra-colors-fg)"
    />
    <text
      x={x}
      y={y}
      textAnchor="middle"
      dominantBaseline="central"
      fontSize={11}
      fontWeight={600}
      fill="var(--chakra-colors-bg)">
      {number}
    </text>
  </g>
);
