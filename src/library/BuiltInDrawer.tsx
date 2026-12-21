import {
  Badge,
  Button,
  CloseButton,
  Drawer,
  Flex,
  HStack,
  Portal,
  Skeleton,
  Stack,
  Stat,
  Text,
} from '@chakra-ui/react';
import { useMemo, useState } from 'react';
import { LuCalendarPlus, LuLibrary, LuPlay } from 'react-icons/lu';
import { useNavigate } from 'react-router-dom';
import { formatDuration } from '@/calendar/calendar.models';
import { toaster } from '@/components/ui/toaster';
import { errorMessage, showError } from '@/errors';
import { asWorkoutBlock } from '@/workout/workoutBlocks.models';
import { WORKOUT_CATEGORIES } from '@/workout/workoutLibrary.models';
import { BlockList } from '@/workout/WorkoutBlocks';
import { WorkoutProfile } from '@/workout/WorkoutProfile';
import { BuiltInWorkout, describeMainSet, describeRests } from './builtIn.models';
import { DurationSlider } from './DurationSlider';
import { useBuiltInWorkout, useBuiltInWorkouts, useSaveBuiltInWorkout } from './useBuiltInWorkouts';

/** What Plan in the drawer plans */
export interface BuiltInChoice {
  builtInId: string;
  minutes: number;
  name: string;
}

interface BuiltInDrawerProps {
  /** The built-in workout shown; null: closed */
  builtInId: string | null;
  onPlan: (choice: BuiltInChoice) => void;
  /** A workout saved to the library from here, to show it there */
  onShowSaved: (workoutId: number) => void;
  onClose: () => void;
}

/**
 * A built-in workout at the side: pick its length and see it made for that time (its main set,
 * profile and blocks), then ride it, plan it or save it to the library.
 */
export const BuiltInDrawer = ({ builtInId, onPlan, onShowSaved, onClose }: BuiltInDrawerProps) => (
  <Drawer.Root open={builtInId !== null} onOpenChange={(e) => !e.open && onClose()} size="md">
    <Portal>
      <Drawer.Backdrop />
      <Drawer.Positioner>
        <Drawer.Content>
          {builtInId !== null && (
            <Details
              key={builtInId}
              builtInId={builtInId}
              onPlan={onPlan}
              onShowSaved={onShowSaved}
            />
          )}
          <Drawer.CloseTrigger asChild>
            <CloseButton size="sm" />
          </Drawer.CloseTrigger>
        </Drawer.Content>
      </Drawer.Positioner>
    </Portal>
  </Drawer.Root>
);

const Details = ({
  builtInId,
  onPlan,
  onShowSaved,
}: { builtInId: string } & Omit<BuiltInDrawerProps, 'builtInId' | 'onClose'>) => {
  const list = useBuiltInWorkouts();
  const listed = list.data?.find((workout) => workout.builtInId === builtInId);
  const [minutes, setMinutes] = useState<number | null>(null);
  const length = minutes ?? listed?.minutes ?? null;
  const workout = useBuiltInWorkout(builtInId, length);
  const navigate = useNavigate();
  const save = useSaveBuiltInWorkout();

  if (workout.isError) {
    return (
      <Drawer.Body paddingTop={12}>
        <Text color="fg.error">The workout could not be made. {errorMessage(workout.error)}</Text>
      </Drawer.Body>
    );
  }
  if (!workout.data || length === null) {
    return (
      <Drawer.Body paddingTop={12}>
        <Stack gap={4}>
          <Skeleton height="8" />
          <Skeleton height="32" />
        </Stack>
      </Drawer.Body>
    );
  }
  const made = workout.data;

  // The length length, not made.minutes: made is the last length's until the new one arrives.
  const saveToLibrary = () =>
    save.mutate(
      { builtInId, minutes: length },
      {
        onSuccess: (saved) =>
          toaster.create({
            type: 'success',
            title: `${saved.name} is in your library`,
            action: { label: 'Open', onClick: () => onShowSaved(saved.id) },
          }),
        onError: (e) => showError('Failed to save the workout', e),
      }
    );

  return (
    <>
      <Drawer.Header paddingEnd={12}>
        <Stack gap={2}>
          <Drawer.Title>{made.name}</Drawer.Title>
          <Flex>
            <Badge colorPalette="blue">
              {WORKOUT_CATEGORIES.find((c) => c.value === made.category)?.label}
            </Badge>
          </Flex>
        </Stack>
      </Drawer.Header>
      <Drawer.Body>
        <Stack gap={6}>
          <Text>{made.description}</Text>
          <DurationSlider offered={made.offeredMinutes} value={length} onCommit={setMinutes} />
          <MadeWorkout workout={made} loading={workout.isPlaceholderData} />
        </Stack>
      </Drawer.Body>
      <Drawer.Footer justifyContent="flex-end" flexWrap="wrap" rowGap={2}>
        <HStack gap={2} wrap="wrap" justifyContent="flex-end">
          <Button variant="outline" onClick={saveToLibrary} loading={save.isPending}>
            <LuLibrary /> Save to library
          </Button>
          <Button
            variant="outline"
            onClick={() => onPlan({ builtInId, minutes: length, name: made.name })}>
            <LuCalendarPlus /> Plan
          </Button>
          <Button onClick={() => navigate(`/workout?builtIn=${builtInId}&minutes=${length}`)}>
            <LuPlay /> Ride
          </Button>
        </HStack>
      </Drawer.Footer>
    </>
  );
};

/** The workout at the length length: its main set and time in efforts, profile and blocks */
const MadeWorkout = ({ workout, loading }: { workout: BuiltInWorkout; loading: boolean }) => {
  const blocks = useMemo(() => workout.blocks.map(asWorkoutBlock), [workout.blocks]);

  return (
    <Stack gap={6} opacity={loading ? 0.6 : 1} transition="opacity 0.15s" aria-busy={loading}>
      <Stack gap={1}>
        <Text fontWeight="semibold">{describeMainSet(workout.mainSet)}</Text>
        {workout.mainSet && (
          <Text color="fg.muted" textStyle="sm">
            {describeRests(workout.mainSet)}
          </Text>
        )}
      </Stack>
      <Flex gap={8} wrap="wrap">
        <Stat.Root>
          <Stat.Label>Duration</Stat.Label>
          <Stat.ValueText>{formatDuration(workout.durationMs)}</Stat.ValueText>
        </Stat.Root>
        <Stat.Root>
          <Stat.Label>{workout.mainSet ? 'In efforts' : 'Steady'}</Stat.Label>
          <Stat.ValueText>{formatDuration(workout.workMs)}</Stat.ValueText>
        </Stat.Root>
      </Flex>
      <WorkoutProfile blocks={blocks} height="32" />
      <BlockList blocks={blocks} />
    </Stack>
  );
};
