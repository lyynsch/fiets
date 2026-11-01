import {
  Badge,
  Button,
  CloseButton,
  Drawer,
  Editable,
  Flex,
  HStack,
  IconButton,
  List,
  Portal,
  Skeleton,
  Stack,
  Stat,
  Text,
} from '@chakra-ui/react';
import { useMemo, useState } from 'react';
import { LuCalendarPlus, LuPencil, LuPlay, LuTrash2 } from 'react-icons/lu';
import { useNavigate } from 'react-router-dom';
import { formatDuration } from '@/calendar/calendar.models';
import { ConfirmDelete } from '@/components/ConfirmDelete';
import { errorMessage, showError } from '@/errors';
import { asWorkoutBlock } from '@/workout/workoutBlocks.models';
import { WorkoutDetail } from '@/workout/workoutLibrary.models';
import { describeBlock } from '@/workout/workoutProfile.models';
import { WorkoutProfile } from '@/workout/WorkoutProfile';
import { useDeleteWorkout, useRenameWorkout, useWorkout } from '@/workout/useWorkoutLibrary';

interface WorkoutDrawerProps {
  /** The workout shown; null: closed */
  id: number | null;
  onPlan: (id: number) => void;
  onClose: () => void;
}

/** A library workout's details at the side: its blocks, and ride, plan, rename or delete it. */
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
      <Drawer.Footer justifyContent="space-between">
        <ConfirmDelete
          title={`Delete ${workout.data.name}?`}
          description="The workout leaves the library. Its plans and rides stay in the calendar, without its name."
          onConfirm={deleteWorkout}>
          <Button variant="ghost" colorPalette="red" disabled={remove.isPending}>
            <LuTrash2 /> Delete
          </Button>
        </ConfirmDelete>
        <HStack gap={2}>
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

  return (
    <Stack gap={6}>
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
        <List.Root as="ol" variant="plain" gap={2}>
          {blocks.map((block, i) => {
            const { kind, detail } = describeBlock(block);
            return (
              <List.Item key={i} alignItems="baseline" gap={3}>
                <Badge variant="surface" minWidth="20" justifyContent="center">
                  {kind}
                </Badge>
                <Text textStyle="sm">{detail}</Text>
              </List.Item>
            );
          })}
        </List.Root>
      )}
    </Stack>
  );
};
