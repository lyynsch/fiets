import { Badge, Button, Flex, Grid, Heading, HStack } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { useCallback, useMemo } from 'react';
import { LuPause, LuPlay, LuSquare } from 'react-icons/lu';
import { showError } from '@/errors';
import { HeartRateData, RideData } from '@/ride/rideData.models';
import { useLatestEvent } from '@/useTauriEvent';
import { LiveRecording } from '../liveRecording.models';
import { WorkoutChart } from '../WorkoutChart';
import { asWorkoutBlock } from '../workoutBlocks.models';
import { SelectedWorkout } from '../workoutLibrary.models';
import { profileShapes } from '../workoutProfile.models';
import { WorkoutProgress } from '../workoutProgress.models';
import {
  AVERAGE_MS,
  currentInterval,
  powerDeviation,
  remainingMs,
  rollingAverage,
  sinceTargetChange,
} from './ride.models';
import { IntensityTile, IntervalTile, MetricTile, PowerTile, TotalTile } from './RideTiles';
import { useIntensity } from './useIntensity';
import { useRideKeys } from './useRideKeys';

const command = (name: string, failure: string) => () => {
  invoke(name).catch((e) => showError(failure, e));
};
const pause = command('pause_workout', 'Failed to pause the workout');
const resume = command('resume_workout', 'Failed to resume the workout');
const stop = command('stop_workout', 'Failed to stop the workout');

interface RideScreenProps {
  progress: WorkoutProgress;
  /** The workout being ridden, null until it is loaded */
  workout: SelectedWorkout | null;
  /** The recording so far, null until it is loaded */
  recording: LiveRecording | null;
}

/**
 * What the rider sees while riding: the power against the target, the time left in the
 * interval and in the workout, heart rate, cadence and the intensity, big enough to read from
 * the bike, and the workout with the ride over it. Pause sits at the top; Stop shows only while
 * paused, so a workout can't be ended by a slip.
 */
export const RideScreen = ({ progress, workout, recording }: RideScreenProps) => {
  const paused = progress.phase === 'paused';
  const rideData = useLatestEvent<RideData>('indoor_bike_data');
  const heartRate = useLatestEvent<HeartRateData>('heart_rate');
  const intensity = useIntensity(progress);
  const togglePause = useCallback(() => (paused ? resume() : pause()), [paused]);
  useRideKeys({ onStep: intensity.step, onTogglePause: togglePause });

  const blocks = useMemo(() => workout?.blocks.map(asWorkoutBlock) ?? [], [workout]);
  const shapes = useMemo(() => profileShapes(blocks), [blocks]);
  const interval = currentInterval(shapes, progress.elapsedMs);

  const deviation = recording
    ? powerDeviation({
        powerW: rollingAverage(recording.series.power, AVERAGE_MS),
        targetW: progress.targetPower,
        sinceTargetChangeMs: sinceTargetChange(
          recording.series.targetPower,
          recording.series.power
        ),
      })
    : powerDeviation({ powerW: null, targetW: null, sinceTargetChangeMs: null });

  const cadence = rideData?.cadence != null ? Math.round(rideData.cadence) : null;

  return (
    <Flex direction="column" gap={{ base: 3, lg: 4 }}>
      <Flex alignItems="center" justifyContent="space-between" gap={3} wrap="wrap">
        <HStack gap={3} minWidth={0}>
          <Heading as="h1" size="lg" truncate>
            {workout?.name ?? 'Workout'}
          </Heading>
          {paused && (
            <Badge colorPalette="orange" size="lg">
              Paused
            </Badge>
          )}
        </HStack>
        <HStack gap={2}>
          {paused ? (
            <>
              <Button size="sm" onClick={resume}>
                <LuPlay /> Resume
              </Button>
              <Button size="sm" variant="outline" colorPalette="red" onClick={stop}>
                <LuSquare /> Stop
              </Button>
            </>
          ) : (
            <Button size="sm" variant="outline" onClick={pause}>
              <LuPause /> Pause
            </Button>
          )}
        </HStack>
      </Flex>

      <Grid
        templateColumns={{ base: '1fr', sm: 'repeat(2, 1fr)', lg: '2fr 1fr 1fr' }}
        gap={{ base: 3, lg: 4 }}>
        <PowerTile
          powerW={rideData?.power ?? null}
          targetW={progress.targetPower}
          deviation={deviation}
          paused={paused}
        />
        <IntervalTile interval={interval} ftp={progress.ftp} intensity={progress.intensity} />
        <TotalTile
          remainingMs={remainingMs(progress.totalMs, progress.elapsedMs)}
          totalMs={progress.totalMs}
        />
      </Grid>
      <Grid
        templateColumns={{ base: '1fr', sm: 'repeat(2, 1fr)', lg: '1fr 1fr 2fr' }}
        gap={{ base: 3, lg: 4 }}>
        <MetricTile label="Heart rate" value={heartRate?.heartRate ?? null} unit="bpm" />
        <MetricTile
          label="Cadence"
          value={cadence}
          unit="rpm"
          target={progress.targetCadence !== null ? `Target ${progress.targetCadence} rpm` : null}
        />
        <IntensityTile
          percent={intensity.percent}
          onStep={intensity.step}
          onReset={intensity.reset}
        />
      </Grid>

      {blocks.length > 0 && (
        <WorkoutChart
          blocks={blocks}
          ftp={progress.ftp}
          height={{ base: '48', lg: '64' }}
          ride={{
            elapsedMs: progress.elapsedMs,
            intensity: progress.intensity,
            power: recording?.series.power ?? EMPTY,
            heartRate: recording?.series.heartRate ?? EMPTY,
          }}
        />
      )}
    </Flex>
  );
};

const EMPTY = { tMs: [], workoutMs: [], values: [] };
