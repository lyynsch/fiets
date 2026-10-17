import { Flex, Heading, NumberInput, Button, Field } from '@chakra-ui/react';
import { WorkoutSelection } from './WorkoutSelection';
import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { errorMessage } from '@/errors';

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

export const WorkoutPage = () => {
  const [isWorkoutValid, setIsWorkoutValid] = useState(false);
  const [status, setStatus] = useState<WorkoutStatus>('idle');
  const [baseFtp, setBaseFtp] = useState(100);

  // Sent by the backend when all blocks are done (WORKOUT_FINISHED in src-tauri/src/events.rs).
  useEffect(() => {
    const unlisten = listen('workout_finished', () => setStatus('idle'));
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  const startWorkout = useCallback(() => {
    invoke('start_workout', { baseFtp })
      .then(() => {
        setStatus('running');
        console.log('Started workout');
      })
      .catch((e) => {
        console.error(`Failed to start the workout. ${errorMessage(e)}`);
      });
  }, [baseFtp, setStatus]);

  const stopWorkout = useCallback(() => {
    invoke('stop_workout')
      .then(() => {
        setStatus('idle');
        console.log('Stopped workout');
      })
      .catch((e) => {
        console.error(`Failed to stop the workout. ${errorMessage(e)}`);
      });
  }, [setStatus]);

  const pauseWorkout = useCallback(() => {
    invoke('pause_workout')
      .then(() => {
        setStatus('paused');
        console.log('Stopped workout');
      })
      .catch((e) => {
        console.error(`Failed to pause the workout. ${errorMessage(e)}`);
      });
  }, [setStatus]);

  const resumeWorkout = useCallback(() => {
    invoke('resume_workout')
      .then(() => {
        setStatus('running');
        console.log('Stopped workout');
      })
      .catch((e) => {
        console.error(`Failed to resume the workout. ${errorMessage(e)}`);
      });
  }, [setStatus]);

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
        <Button onClick={stopWorkout} disabled={status !== 'running'}>
          Stop
        </Button>
      </Flex>
    </Flex>
  );
};
