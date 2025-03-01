import {
  Flex,
  FormControl,
  FormHelperText,
  FormErrorMessage,
  FormLabel,
  Heading,
  NumberInput,
  NumberInputField,
  Button,
} from '@chakra-ui/react';
import { WorkoutSelection } from './WorkoutSelection';
import { useCallback, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';

type WorkoutSettingsProps = {
  onBaseFtpChange: (ftp: number) => void;
};

const WorkoutSettings = ({ onBaseFtpChange }: WorkoutSettingsProps) => {
  const [baseFtp, setBaseFtp] = useState(100);
  const [isValid, setIsValid] = useState(true);

  const isValidInput = (asNumber: number) =>
    typeof asNumber === 'number' && asNumber === asNumber && asNumber <= 800 && asNumber >= 10;

  return (
    <FormControl>
      <FormLabel>Base watts (FTP)</FormLabel>
      <NumberInput
        defaultValue={baseFtp}
        min={10}
        max={800}
        onChange={(_, asNumber) => {
          const valid = isValidInput(asNumber);
          setIsValid(valid);
          if (valid) {
            setBaseFtp(asNumber);
            onBaseFtpChange(asNumber);
          }
        }}>
        <NumberInputField />
      </NumberInput>
      {isValid ? (
        <FormHelperText>Enter the base watts for the workout</FormHelperText>
      ) : (
        <FormErrorMessage>The value must be between 10 and 800</FormErrorMessage>
      )}
    </FormControl>
  );
};

type WorkoutStatus = 'idle' | 'running' | 'paused';

export const WorkoutPage = () => {
  const [isWorkoutValid, setIsWorkoutValid] = useState(false);
  const [status, setStatus] = useState<WorkoutStatus>('idle');
  const [baseFtp, setBaseFtp] = useState(100);

  const startWorkout = useCallback(() => {
    invoke('start_workout', { baseFtp })
      .then(() => {
        setStatus('running');
        console.log('Started workout');
      })
      .catch((e) => {
        console.error(`Failed to start the workout. ${e}`);
      });
  }, [baseFtp, setStatus]);

  const stopWorkout = useCallback(() => {
    invoke('stop_workout')
      .then(() => {
        setStatus('idle');
        console.log('Stopped workout');
      })
      .catch((e) => {
        console.error(`Failed to stop the workout. ${e}`);
      });
  }, [setStatus]);

  const pauseWorkout = useCallback(() => {
    invoke('pause_workout')
      .then(() => {
        setStatus('paused');
        console.log('Stopped workout');
      })
      .catch((e) => {
        console.error(`Failed to stop the workout. ${e}`);
      });
  }, [setStatus]);

  const resumeWorkout = useCallback(() => {
    invoke('resume_workout')
      .then(() => {
        setStatus('running');
        console.log('Stopped workout');
      })
      .catch((e) => {
        console.error(`Failed to stop the workout. ${e}`);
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
