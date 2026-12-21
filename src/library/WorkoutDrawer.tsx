import {
  Button,
  CloseButton,
  Drawer,
  Editable,
  Flex,
  HStack,
  IconButton,
  Portal,
  Skeleton,
  Stack,
  Stat,
  Text,
} from '@chakra-ui/react';
import { useMemo, useState } from 'react';
import { LuCalendarPlus, LuPencil, LuPlay, LuSquarePen, LuTrash2 } from 'react-icons/lu';
import { useNavigate } from 'react-router-dom';
import { formatDuration } from '@/calendar/calendar.models';
import { ConfirmDelete } from '@/components/ConfirmDelete';
import { errorMessage, showError } from '@/errors';
import { asWorkoutBlock } from '@/workout/workoutBlocks.models';
import { WorkoutDetail } from '@/workout/workoutLibrary.models';
import { BlockList } from '@/workout/WorkoutBlocks';
import { WorkoutProfile } from '@/workout/WorkoutProfile';
import {
  useDeleteWorkout,
  useRenameWorkout,
  useSetWorkoutLength,
  useWorkout,
} from '@/workout/useWorkoutLibrary';
import { DurationSlider } from './DurationSlider';
import { WorkoutLabels } from './WorkoutLabels';

interface WorkoutDrawerProps {
  /** The workout shown; null: closed */
  id: number | null;
  onPlan: (id: number) => void;
  onClose: () => void;
}

/**
 * A library workout's details at the side: its blocks, and ride, plan, rename or delete it. One
 * made from a built-in workout can be made again at another length.
 */
export const WorkoutDrawer = ({ id, onPlan, onClose }: WorkoutDrawerProps) => (
  <Drawer.Root open={id !== null} onOpenChange={(e) => !e.open && onClose()} size="md">
    <Portal>
      <Drawer.Backdrop />
      <Drawer.Positioner>
        <Drawer.Content>
          {id !== null && <Details key={id} id={id} onPlan={onPlan} onClose={onClose} />}
          <Drawer.CloseTrigger asChild>
            <CloseButton size="sm" />
          </Drawer.CloseTrigger>
        </Drawer.Content>
      </Drawer.Positioner>
    </Portal>
  </Drawer.Root>
);

const Details = ({ id, onPlan, onClose }: { id: number } & Omit<WorkoutDrawerProps, 'id'>) => {
  const workout = useWorkout(id);
  const navigate = useNavigate();
  const remove = useDeleteWorkout();

  const deleteWorkout = () => {
    remove.mutate(id, {
      onSuccess: onClose,
      onError: (e) => showError('Failed to delete the workout', e),
    });
  };

  if (workout.isPending) {
    return (
      <Drawer.Body paddingTop={12}>
        <Stack gap={4}>
          <Skeleton height="8" />
          <Skeleton height="32" />
        </Stack>
      </Drawer.Body>
    );
  }
  if (workout.isError) {
    return (
      <Drawer.Body paddingTop={12}>
        <Text color="fg.error">The workout could not be loaded. {errorMessage(workout.error)}</Text>
      </Drawer.Body>
    );
  }

  return (
    <>
      <Drawer.Header paddingEnd={12}>
        {/* Keyed by the name, so it starts over when a rename went through. */}
        <WorkoutName key={workout.data.name} id={id} name={workout.data.name} />
      </Drawer.Header>
      <Drawer.Body>
        <WorkoutContent workout={workout.data} />
      </Drawer.Body>
      <Drawer.Footer justifyContent="space-between" flexWrap="wrap" rowGap={2}>
        <ConfirmDelete
          title={`Delete ${workout.data.name}?`}
          description="The workout leaves the library. Its plans and rides stay in the calendar, without its name."
          onConfirm={deleteWorkout}>
          <Button variant="ghost" colorPalette="red" disabled={remove.isPending}>
            <LuTrash2 /> Delete
          </Button>
        </ConfirmDelete>
        <HStack gap={2} wrap="wrap" justifyContent="flex-end">
          <Button variant="outline" onClick={() => navigate(`/library/${id}/edit`)}>
            <LuSquarePen /> Edit
          </Button>
          <Button variant="outline" onClick={() => onPlan(id)}>
            <LuCalendarPlus /> Plan
          </Button>
          <Button onClick={() => navigate(`/workout?workout=${id}`)}>
            <LuPlay /> Ride
          </Button>
        </HStack>
      </Drawer.Footer>
    </>
  );
};

/** The title, renamed in place (double click or the pencil). */
const WorkoutName = ({ id, name }: { id: number; name: string }) => {
  const [draft, setDraft] = useState(name);
  const rename = useRenameWorkout();

  const commit = (value: string) => {
    if (value === name) {
      return;
    }
    rename.mutate(
      { id, name: value },
      {
        onError: (e) => {
          setDraft(name);
          showError('Failed to rename the workout', e);
        },
      }
    );
  };

  return (
    <Editable.Root
      value={draft}
      onValueChange={(e) => setDraft(e.value)}
      onValueCommit={(e) => commit(e.value)}
      onValueRevert={() => setDraft(name)}
      activationMode="dblclick"
      submitMode="both"
      textStyle="xl"
      fontWeight="semibold">
      <Editable.Preview />
      <Editable.Input aria-label="Workout name" />
      <Editable.Control>
        <Editable.EditTrigger asChild>
          <IconButton variant="ghost" size="xs" aria-label="Rename workout">
            <LuPencil />
          </IconButton>
        </Editable.EditTrigger>
      </Editable.Control>
    </Editable.Root>
  );
};

const WorkoutContent = ({ workout }: { workout: WorkoutDetail }) => {
  const blocks = useMemo(() => workout.blocks.map(asWorkoutBlock), [workout.blocks]);
  const setLength = useSetWorkoutLength();

  return (
    <Stack gap={6}>
      <WorkoutLabels category={workout.category} tags={workout.tags} />
      {workout.builtIn && (
        <Stack gap={1}>
          <DurationSlider
            offered={workout.builtIn.offeredMinutes}
            value={workout.builtIn.minutes}
            disabled={setLength.isPending}
            onCommit={(minutes) =>
              setLength.mutate(
                { id: workout.id, minutes },
                { onError: (e) => showError('Failed to change the length', e) }
              )
            }
          />
          <Text color="fg.muted" textStyle="sm">
            Made from a built-in workout: a new length makes it again for that time. Its plans ride
            the new one. Editing its blocks ends this.
          </Text>
        </Stack>
      )}
      <Flex gap={8}>
        <Stat.Root>
          <Stat.Label>Duration</Stat.Label>
          <Stat.ValueText>{formatDuration(workout.durationMs)}</Stat.ValueText>
        </Stat.Root>
        <Stat.Root>
          <Stat.Label>Blocks</Stat.Label>
          <Stat.ValueText>{blocks.length}</Stat.ValueText>
        </Stat.Root>
      </Flex>
      <WorkoutProfile blocks={blocks} height="32" />
      {blocks.length === 0 ? (
        <Text color="fg.muted">This workout has no blocks.</Text>
      ) : (
        <BlockList blocks={blocks} cues={workout.cues} />
      )}
    </Stack>
  );
};
