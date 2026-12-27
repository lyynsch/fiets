import { Box, Button, Flex, Grid, Heading } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { useCallback, useMemo } from 'react';
import { LuPause } from 'react-icons/lu';
import { showError } from '@/errors';
import { HeartRateData, RideData } from '@/ride/rideData.models';
import { useLatestEvent } from '@/useTauriEvent';
import { LiveRecording } from '../liveRecording.models';
import { WorkoutChart } from '../WorkoutChart';
import { asWorkoutBlock } from '../workoutBlocks.models';
import { SelectedWorkout } from '../workoutLibrary.models';
import { liveShapes, profileShapes } from '../workoutProfile.models';
import { WorkoutProgress } from '../workoutProgress.models';
import {
  AVERAGE_MS,
  currentInterval,
  powerDeviation,
  remainingMs,
  rollingAverage,
  sinceTargetChange,
} from './ride.models';
import { CueBanner } from './CueBanner';
import { PauseOverlay } from './PauseOverlay';
import { RideControls } from './RideControls';
import { IntervalTile, MetricTile, PowerTile, TotalTile } from './RideTiles';
import { useErgToggle } from './useErgToggle';
import { useIntensity } from './useIntensity';
import { useIntervalCommands } from './useIntervalCommands';
import { useIntervalOffset } from './useIntervalOffset';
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
 * What the rider sees while riding: the workout's messages (for one that has any), the power
 * against the target, the time left in the interval and in the workout, heart rate and
 * cadence, big enough to read from the bike, the workout with the ride over it, and at the
 * bottom the interval's offset, the intensity, ERG on or off, and holding, extending, repeating
 * or skipping the interval. Pause sits at the top; Stop shows only on the overlay while paused,
 * so a workout can't be ended by a slip.
 *
 * From `md` on it fills the window's height without scrolling: the values scale with it and
 * the chart takes what is left. A phone stacks the tiles and scrolls.
 */
export const RideScreen = ({ progress, workout, recording }: RideScreenProps) => {
  const paused = progress.phase === 'paused';
  const rideData = useLatestEvent<RideData>('indoor_bike_data');
  const heartRate = useLatestEvent<HeartRateData>('heart_rate');
  const intensity = useIntensity(progress);
  const togglePause = useCallback(() => (paused ? resume() : pause()), [paused]);
  const blocks = useMemo(() => workout?.blocks.map(asWorkoutBlock) ?? [], [workout]);
  const hasCues = (workout?.cues.length ?? 0) > 0;
  const planned = useMemo(() => profileShapes(blocks), [blocks]);
  const shapes = useMemo(() => liveShapes(planned, progress.steps), [planned, progress.steps]);
  const interval = currentInterval(shapes, progress.elapsedMs);

  const offset = useIntervalOffset(progress, interval);
  const erg = useErgToggle(progress, interval);
  const { skip, extend, toggleHold, repeat } = useIntervalCommands(progress, interval);
  useRideKeys({
    onStep: intensity.step,
    onStepInterval: offset.step,
    onSkip: () => skip?.(),
    onExtend: () => extend?.(),
    onToggleHold: () => toggleHold?.(),
    onRepeat: () => repeat?.(),
    onToggleErg: () => erg.toggle?.(),
    onTogglePause: togglePause,
  });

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
    <Flex direction="column" gap={GAP} height={FILL_HEIGHT}>
      <Flex alignItems="center" justifyContent="space-between" gap={3} wrap="wrap" minHeight="9">
        <Heading
          as="h1"
          size="lg"
          truncate
          minWidth={0}
          flexShrink={hasCues ? 0 : 1}
          maxWidth="full">
          {workout?.name ?? 'Workout'}
        </Heading>
        {hasCues && (
          // Between the name and Pause, on a line of its own in a narrow window
          <Box flex="1 1 0" minWidth={{ base: 'full', md: '0' }} order={{ base: 1, md: 0 }}>
            <CueBanner message={progress.cue} />
          </Box>
        )}
        {!paused && (
          <Button size="sm" variant="outline" onClick={pause}>
            <LuPause /> Pause
          </Button>
        )}
      </Flex>

      <Box position="relative">
        <Flex direction="column" gap={GAP}>
          <Grid
            templateColumns={{ base: '1fr', sm: 'repeat(2, 1fr)', md: '2fr 1fr 1fr' }}
            gap={GAP}>
            <PowerTile
              powerW={rideData?.power ?? null}
              targetW={progress.targetPower}
              targetResistance={progress.targetResistance}
              plannedW={progress.ergOff?.plannedPower ?? null}
              deviation={deviation}
              paused={paused}
            />
            <IntervalTile
              interval={interval}
              ftp={progress.ftp}
              intensity={progress.intensity}
              held={progress.held}
            />
            <TotalTile
              remainingMs={remainingMs(progress.totalMs, progress.elapsedMs)}
              totalMs={progress.totalMs}
            />
          </Grid>
          <Grid templateColumns={{ base: '1fr', sm: 'repeat(2, 1fr)' }} gap={GAP}>
            <MetricTile label="Heart rate" value={heartRate?.heartRate ?? null} unit="bpm" />
            <MetricTile
              label="Cadence"
              value={cadence}
              unit="rpm"
              target={
                progress.targetCadence !== null ? `Target ${progress.targetCadence} rpm` : null
              }
            />
          </Grid>
        </Flex>
        {paused && (
          <PauseOverlay
            waitsForPedalling={progress.waitsForPedalling}
            started={!progress.waitsToStart}
            onResume={resume}
            onStop={stop}
          />
        )}
      </Box>

      {blocks.length > 0 && (
        <WorkoutChart
          blocks={blocks}
          ftp={progress.ftp}
          height={{ base: '48', md: 'auto' }}
          flex={{ md: 1 }}
          minHeight={{ md: '24' }}
          ride={{
            elapsedMs: progress.elapsedMs,
            intensity: progress.intensity,
            steps: progress.steps,
            skips: recording?.skips ?? [],
            power: recording?.series.power ?? EMPTY,
            heartRate: recording?.series.heartRate ?? EMPTY,
          }}
        />
      )}

      <RideControls
        offset={offset}
        erg={erg}
        hold={{ held: progress.held, toggle: toggleHold }}
        onExtend={extend}
        repeat={{ addsMs: progress.repeatMs, onRepeat: repeat }}
        onSkip={skip}
        intensity={intensity}
      />
    </Flex>
  );
};

const EMPTY = { tMs: [], workoutMs: [], values: [] };

/** Between the parts, smaller on a short window */
const GAP = { base: 3, md: 'clamp(0.5rem, 1.6vh, 1rem)' };

/** The window's height less the page's margins above and below (`AppShell`'s `Container`) */
const FILL_HEIGHT = { md: 'calc(100dvh - 3rem)', lg: 'calc(100dvh - 4rem)' };
