import { Flex, Heading, NumberInput, Button, Field, Text } from '@chakra-ui/react';
import { WorkoutSelection } from './WorkoutSelection';
import { useCallback, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { showError } from '@/errors';
import { RideDataDisplay } from '@/ride';
import { useWorkoutProgress } from './useWorkoutProgress';
import { IntensityControl } from './IntensityControl';
import { WorkoutProgress } from './workoutProgress.models';

type WorkoutSettingsProps = {
  onBaseFtpChange: (ftp: number) => void;
};

const WorkoutSettings = ({ onBaseFtpChange }: WorkoutSettingsProps) => {
  const [baseFtp, setBaseFtp] = useState(100);
  const [isValid, setIsValid] = useState(true);

  const isValidInput = (asNumber: number) =>
    typeof asNumber === 'number' && asNumber === asNumber && asNumber <= 800 && asNumber >= 10;

  return (
    <Field.Root invalid={!isValid}>
      <Field.Label>Base watts (FTP)</Field.Label>
      <NumberInput.Root
        defaultValue={`${baseFtp}`}
        min={10}
        max={800}
        onValueChange={(e) => {
          const value = e.valueAsNumber;
          const valid = isValidInput(e.valueAsNumber);
          setIsValid(valid);
          if (valid) {
            setBaseFtp(value);
            onBaseFtpChange(value);
          }
        }}>
        <NumberInput.Control />

        <NumberInput.Input />
      </NumberInput.Root>
      <Field.HelperText>Enter the base watts for the workout</Field.HelperText>
      <Field.ErrorText>The value must be between 10 and 800</Field.ErrorText>
    </Field.Root>
  );
};

type WorkoutStatus = 'idle' | 'running' | 'paused';

/** What the buttons follow. A finished or stopped workout leaves the page idle. */
const statusOf = (progress: WorkoutProgress | null | undefined): WorkoutStatus => {
  switch (progress?.phase) {
    case 'running':
      return 'running';
    case 'paused':
      return 'paused';
    default:
      return 'idle';
  }
};

/** m:ss */
const formatTime = (ms: number): string => {
  const seconds = Math.floor(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
};

export const WorkoutPage = () => {
  const [isWorkoutValid, setIsWorkoutValid] = useState(false);
  const [baseFtp, setBaseFtp] = useState(100);
  // The backend's, so pauses on the trainer and a workout that ends or is stopped show here.
  const { data: progress } = useWorkoutProgress();
  const status = statusOf(progress);

  const startWorkout = useCallback(() => {
    invoke('start_workout', { baseFtp }).catch((e) => {
      showError('Failed to start the workout', e);
    });
  }, [baseFtp]);

  const stopWorkout = useCallback(() => {
    invoke('stop_workout').catch((e) => {
      showError('Failed to stop the workout', e);
    });
  }, []);

  const pauseWorkout = useCallback(() => {
    invoke('pause_workout').catch((e) => {
      showError('Failed to pause the workout', e);
    });
  }, []);

  const resumeWorkout = useCallback(() => {
    invoke('resume_workout').catch((e) => {
      showError('Failed to resume the workout', e);
    });
  }, []);

  return (
    <Flex direction="column" rowGap={16}>
      <Heading size="xl">Workout</Heading>
      <Flex direction="column" rowGap={8}>
        <WorkoutSettings onBaseFtpChange={setBaseFtp} />
        <WorkoutSelection onIsValidChanged={setIsWorkoutValid} />
      </Flex>
      <Flex>
        <Button
          onClick={startWorkout}
          disabled={!isWorkoutValid || (isWorkoutValid && status !== 'idle')}>
          Start
        </Button>
        <Button onClick={pauseWorkout} disabled={status !== 'running'}>
          Pause
        </Button>
        <Button onClick={resumeWorkout} disabled={status !== 'paused'}>
          Resume
        </Button>
        <Button onClick={stopWorkout} disabled={status === 'idle'}>
          Stop
        </Button>
      </Flex>
      {progress && status !== 'idle' && (
        <Flex direction="column" rowGap={4}>
          <Text>
            {status === 'paused' ? 'Paused' : 'Running'}: {formatTime(progress.elapsedMs)} /{' '}
            {formatTime(progress.totalMs)}
            {progress.targetPower !== null && `, ${progress.targetPower} W`}
          </Text>
          <IntensityControl progress={progress} />
        </Flex>
      )}
      <RideDataDisplay />
    </Flex>
  );
};
