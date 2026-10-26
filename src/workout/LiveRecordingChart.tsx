import { Box, Flex, Heading } from '@chakra-ui/react';
import { useMemo } from 'react';
import {
  CartesianGrid,
  Legend,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts';
import { useColorModeValue } from '@/components/ui/color-mode';
import { LiveRecording, Points } from './liveRecording.models';

/** Categorical slots 1-3 of the dataviz reference palette, light and dark */
const SERIES = {
  power: { light: '#2a78d6', dark: '#3987e5' },
  targetPower: { light: '#eb6834', dark: '#d95926' },
  heartRate: { light: '#1baf7a', dark: '#199e70' },
};
const MUTED_INK = 'var(--chakra-colors-fg-muted)';
const GRID = 'var(--chakra-colors-border-muted)';

interface Point {
  /** workout time, ms */
  x: number;
  y: number | null;
}

/** m:ss */
const formatWorkoutTime = (ms: number): string => {
  const seconds = Math.floor(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
};

const toPoints = <T extends number | null>(points: Points<T>): Point[] =>
  points.workoutMs.map((x, i) => ({ x, y: points.values[i] }));

/**
 * The recording as it grows, over workout time (pauses left out): the power with the target
 * the workout set, and the heart rate below it, each on its own axis.
 */
export const LiveRecordingChart = ({ recording }: { recording: LiveRecording }) => {
  const mode = useColorModeValue<'light' | 'dark'>('light', 'dark');
  const { power, targetPower, heartRate, end } = useMemo(() => {
    const series = recording.series;
    const end = Math.max(
      0,
      ...[series.power, series.heartRate, series.targetPower].map(
        (points) => points.workoutMs[points.workoutMs.length - 1] ?? 0
      )
    );
    // A target holds until the next one, so it reaches up to now.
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
  }, [recording]);

  const xAxis = (
    <XAxis
      dataKey="x"
      type="number"
      domain={[0, Math.max(end, 60_000)]}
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
        <ResponsiveContainer width="100%" height={220}>
          <LineChart margin={{ top: 8, right: 16, bottom: 0, left: 0 }}>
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
