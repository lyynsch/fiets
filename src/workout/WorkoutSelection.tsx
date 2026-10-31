import { Box, Button, Flex, Heading, Stack, StackSeparator, Text } from '@chakra-ui/react';
import { open } from '@tauri-apps/plugin-dialog';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { errorMessage, showError } from '@/errors';
import { useSelectPlannedWorkout } from '@/plan/usePlannedWorkouts';
import { asWorkoutBlock } from './workoutBlocks.models';
import { Block } from './WorkoutBlocks';
import { WorkoutLibraryList } from './WorkoutLibraryList';
import { SelectedWorkout, WorkoutSummary } from './workoutLibrary.models';
import { useImportWorkout, useSelectWorkout, useWorkouts } from './useWorkoutLibrary';

export type WorkoutSelectionProps = {
  onIsValidChanged: (isValid: boolean) => void;
};

/**
 * The workout library: import a workout file into it, and select the workout to ride. Opened
 * as `/workout?plan=<id>` (Ride on a plan in the calendar) it selects that plan's workout, as
 * `/workout?workout=<id>` (Ride again on a ride in the calendar) that library workout.
 */
export const WorkoutSelection = ({ onIsValidChanged }: WorkoutSelectionProps) => {
  const [selected, setSelected] = useState<SelectedWorkout | null>(null);
  const workouts = useWorkouts();
  const importWorkout = useImportWorkout();
  const selectWorkout = useSelectWorkout();
  const selectPlannedWorkout = useSelectPlannedWorkout();
  const [searchParams, setSearchParams] = useSearchParams();
  const planId = searchParams.get('plan');
  const workoutId = searchParams.get('workout');

  const onSelected = useCallback(
    (workout: SelectedWorkout) => {
      setSelected(workout);
      onIsValidChanged(workout.blocks.length > 0);
    },
    [onIsValidChanged]
  );

  const select = useCallback(
    (id: number) => {
      selectWorkout.mutate(id, {
        onSuccess: onSelected,
        onError: (e) => showError('Failed to select the workout', e),
      });
    },
    [selectWorkout.mutate, onSelected]
  );

  useEffect(() => {
    if (planId === null && workoutId === null) {
      return;
    }
    // Once: a reload or another selection doesn't select it again.
    setSearchParams({}, { replace: true });
    if (planId !== null) {
      selectPlannedWorkout.mutate(Number(planId), {
        onSuccess: onSelected,
        onError: (e) => showError('Failed to select the planned workout', e),
      });
    } else {
      select(Number(workoutId));
    }
  }, [planId, workoutId, setSearchParams, selectPlannedWorkout.mutate, onSelected, select]);

  const importWorkoutFile = useCallback(async () => {
    const file = await open({
      title: 'Import a workout',
      multiple: false,
      filters: [
        {
          name: 'Workout',
          extensions: ['zwo'],
        },
      ],
    });
    if (file === null) {
      return;
    }

    importWorkout.mutate(file, {
      onSuccess: (workout) => select(workout.id),
      onError: (e) => showError('Failed to import the workout', e),
    });
  }, [importWorkout.mutate, select]);

  const onDeleted = useCallback(
    (workout: WorkoutSummary) => {
      if (workout.id === selected?.id) {
        setSelected(null);
        onIsValidChanged(false);
      }
    },
    [selected, onIsValidChanged]
  );

  const blocks = useMemo(
    () => selected?.blocks.map((block, i) => <Block key={i} block={asWorkoutBlock(block)} />) ?? [],
    [selected]
  );

  return (
    <Flex direction="column" rowGap={16}>
      <Flex direction="column" rowGap={4}>
        <Heading size="md">Workouts</Heading>
        {workouts.isError ? (
          <Text color="fg.error">
            The workouts could not be loaded. {errorMessage(workouts.error)}
          </Text>
        ) : (
          <WorkoutLibraryList
            workouts={workouts.data ?? []}
            selectedId={selected?.id ?? null}
            onSelect={(workout) => select(workout.id)}
            onDeleted={onDeleted}
          />
        )}
        <Box>
          <Button size="md" onClick={importWorkoutFile} loading={importWorkout.isPending}>
            Import workout file
          </Button>
        </Box>
      </Flex>
      {selected && (
        <Flex flexDirection="column" rowGap={8}>
          <Heading size="md">{selected.name}</Heading>
          {blocks.length > 0 ? (
            <Stack separator={<StackSeparator />} gap="4">
              {blocks}
            </Stack>
          ) : (
            <Text>No workout blocks found</Text>
          )}
        </Flex>
      )}
    </Flex>
  );
};
