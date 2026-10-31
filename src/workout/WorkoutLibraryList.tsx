import { Badge, Editable, Flex, IconButton, Text } from '@chakra-ui/react';
import { useState } from 'react';
import { LuPencil, LuTrash2 } from 'react-icons/lu';
import { ConfirmDelete } from '@/components/ConfirmDelete';
import { showError } from '@/errors';
import { useDeleteWorkout, useRenameWorkout } from './useWorkoutLibrary';
import { WorkoutSummary } from './workoutLibrary.models';

interface WorkoutLibraryListProps {
  workouts: WorkoutSummary[];
  selectedId: number | null;
  onSelect: (workout: WorkoutSummary) => void;
  onDeleted: (workout: WorkoutSummary) => void;
}

/**
 * The workouts in the library. Clicking one selects it; it can be renamed in place (double
 * click or the pencil) and deleted.
 */
export const WorkoutLibraryList = ({
  workouts,
  selectedId,
  onSelect,
  onDeleted,
}: WorkoutLibraryListProps) => {
  if (workouts.length === 0) {
    return <Text>No workouts yet. Import a workout file.</Text>;
  }

  return (
    <Flex direction="column" rowGap={1}>
      {/* Keyed by the name too, so a row starts over when its name changed. */}
      {workouts.map((workout) => (
        <WorkoutListItem
          key={`${workout.id}:${workout.name}`}
          workout={workout}
          isSelected={workout.id === selectedId}
          onSelect={onSelect}
          onDeleted={onDeleted}
        />
      ))}
    </Flex>
  );
};

interface WorkoutListItemProps {
  workout: WorkoutSummary;
  isSelected: boolean;
  onSelect: (workout: WorkoutSummary) => void;
  onDeleted: (workout: WorkoutSummary) => void;
}

const WorkoutListItem = ({ workout, isSelected, onSelect, onDeleted }: WorkoutListItemProps) => {
  // What the input shows while renaming; back to the stored name when a rename fails.
  const [draft, setDraft] = useState(workout.name);
  const rename = useRenameWorkout();
  const remove = useDeleteWorkout();

  const commitRename = (name: string) => {
    if (name === workout.name) {
      return;
    }
    rename.mutate(
      { id: workout.id, name },
      {
        onError: (e) => {
          setDraft(workout.name);
          showError('Failed to rename the workout', e);
        },
      }
    );
  };

  const deleteWorkout = () => {
    remove.mutate(workout.id, {
      onSuccess: () => onDeleted(workout),
      onError: (e) => showError('Failed to delete the workout', e),
    });
  };

  return (
    <Flex columnGap={2} alignItems="center">
      <Editable.Root
        value={draft}
        onValueChange={(e) => setDraft(e.value)}
        onValueCommit={(e) => commitRename(e.value)}
        onValueRevert={() => setDraft(workout.name)}
        activationMode="dblclick"
        submitMode="both"
        width="auto"
        flex="1">
        <Editable.Preview
          cursor="pointer"
          fontWeight={isSelected ? 'bold' : 'normal'}
          onClick={() => onSelect(workout)}
        />
        <Editable.Input aria-label="Workout name" />
        <Editable.Control>
          <Editable.EditTrigger asChild>
            <IconButton variant="ghost" size="xs" aria-label="Rename workout">
              <LuPencil />
            </IconButton>
          </Editable.EditTrigger>
        </Editable.Control>
      </Editable.Root>
      {isSelected && <Badge colorPalette="blue">Selected</Badge>}
      <ConfirmDelete
        title={`Delete ${workout.name}?`}
        description="The workout leaves the library. Its plans and rides stay in the calendar, without its name."
        onConfirm={deleteWorkout}>
        <IconButton
          variant="ghost"
          size="xs"
          aria-label="Delete workout"
          disabled={remove.isPending}>
          <LuTrash2 />
        </IconButton>
      </ConfirmDelete>
    </Flex>
  );
};
