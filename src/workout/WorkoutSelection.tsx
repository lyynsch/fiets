import { Box, Button, Flex, Heading, Stack, StackSeparator, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { useCallback, useMemo, useState } from 'react';
import { asWorkoutBlock, WorkoutBlock } from './workoutBlocks.models';
import { Block } from './WorkoutBlocks';
import { errorMessage } from '@/errors';

export type WorkoutSelectionProps = {
  onIsValidChanged: (isValid: boolean) => void;
};

export const WorkoutSelection = ({ onIsValidChanged }: WorkoutSelectionProps) => {
  const [blocks, setBlocks] = useState<WorkoutBlock[]>([]);

  const parseWorkoutFile = useCallback(async () => {
    const file = await open({
      title: 'Select a workout',
      multiple: false,
      filters: [
        {
          name: 'Workout',
          extensions: ['zwo'],
        },
      ],
    });

    if (file === null) {
      console.log('No file was selected');
      return;
    }

    invoke<Record<string, unknown>[]>('parse_workout', { file })
      .then((result) => {
        console.log(result);
        const workoutBlocks = result.map((block) => asWorkoutBlock(block));
        setBlocks(workoutBlocks);
        onIsValidChanged(workoutBlocks?.length > 0);
      })
      .catch((e) => console.error(`Failed to parse the workout. ${errorMessage(e)}`));
  }, [setBlocks]);

  let mappedBlocks = useMemo(() => blocks?.map((b, i) => <Block key={i} block={b} />), [blocks]);

  return (
    <Flex direction="column" rowGap={16}>
      <Box>
        <Heading size="md">Workouts</Heading>
        <Button size="md" onClick={parseWorkoutFile}>
          Open workout file
        </Button>
      </Box>
      {blocks ? (
        <Flex flexDirection="column" rowGap={8}>
          <Heading size="md">Your workout</Heading>
          <Stack separator={<StackSeparator />} gap="4">
            {mappedBlocks}
          </Stack>
        </Flex>
      ) : (
        <Text>{'No workout blocks found'}</Text>
      )}
    </Flex>
  );
};
