import {
  Badge,
  Button,
  CloseButton,
  Drawer,
  Field,
  Flex,
  Heading,
  Portal,
  Stack,
  Text,
  Textarea,
} from '@chakra-ui/react';
import { useState } from 'react';
import { LuLibrary, LuRefreshCw } from 'react-icons/lu';
import { useNavigate } from 'react-router-dom';
import { ConfirmDelete } from '@/components/ConfirmDelete';
import { DateField } from '@/components/DateField';
import { toaster } from '@/components/ui/toaster';
import { errorMessage, showError } from '@/errors';
import { CompletedWorkoutSummary, END_LABELS } from '@/history/history.models';
import { PerceivedEffortPicker } from '@/history/PerceivedEffortPicker';
import { RideStatsGrid } from '@/history/RideStats';
import { useCompletedWorkout, useDeleteCompletedWorkout } from '@/history/useHistory';
import { RideUpload } from '@/intervals/RideUpload';
import { fromDateInput, toDateInput } from '@/plan/plan.models';
import { DurationSlider } from '@/library/DurationSlider';
import {
  useDeletePlannedWorkout,
  useReschedulePlannedWorkout,
  useSetPlannedWorkoutLength,
  useSetPlannedWorkoutNote,
} from '@/plan/usePlannedWorkouts';
import { formatDateTime, useDateFormat } from '@/profile';
import { RecordingChart } from '@/workout/RecordingChart';
import { useCopyWorkoutToLibrary } from '@/workout/useWorkoutLibrary';
import { DELETED_WORKOUT, EntrySelection, PlanEntry, formatDuration } from './calendar.models';
import { StatusBadge } from './EntryStatus';

interface EntryDrawerProps {
  selection: EntrySelection | null;
  /** The selected plan, if a plan is selected and still there */
  plan: PlanEntry | undefined;
  /** The selected ride's summary, if a ride is selected and its summary is loaded (among the
   * rides or the plans') */
  ride: CompletedWorkoutSummary | undefined;
  onSelect: (selection: EntrySelection) => void;
  onClose: () => void;
}

/** The selected entry's details at the side: a plan to ride, move or note, or a ride's stats. */
export const EntryDrawer = ({ selection, plan, ride, onSelect, onClose }: EntryDrawerProps) => (
  <Drawer.Root
    open={selection !== null}
    onOpenChange={(e) => !e.open && onClose()}
    size={selection?.kind === 'ride' ? 'lg' : 'sm'}>
    <Portal>
      <Drawer.Backdrop />
      <Drawer.Positioner>
        <Drawer.Content>
          {selection?.kind === 'plan' && plan && (
            <PlanDetails key={plan.id} entry={plan} onSelect={onSelect} onClose={onClose} />
          )}
          {selection?.kind === 'ride' &&
            (ride && !ride.recordedHere ? (
              <RideElsewhere key={ride.id} ride={ride} onClose={onClose} />
            ) : (
              <RideDetails key={selection.id} id={selection.id} onClose={onClose} />
            ))}
          <Drawer.CloseTrigger asChild>
            <CloseButton size="sm" />
          </Drawer.CloseTrigger>
        </Drawer.Content>
      </Drawer.Positioner>
    </Portal>
  </Drawer.Root>
);

interface PlanDetailsProps {
  entry: PlanEntry;
  onSelect: (selection: EntrySelection) => void;
  onClose: () => void;
}

const PlanDetails = ({ entry: { plan, status }, onSelect, onClose }: PlanDetailsProps) => {
  const dateFormat = useDateFormat();
  const navigate = useNavigate();
  const reschedule = useReschedulePlannedWorkout();
  const setNote = useSetPlannedWorkoutNote();
  const remove = useDeletePlannedWorkout();
  const copy = useCopyWorkoutToLibrary();
  const setLength = useSetPlannedWorkoutLength();
  const [note, setNoteDraft] = useState(plan.note ?? '');
  /** The library's copy of the plan's own workout, once made from this drawer */
  const [copiedId, setCopiedId] = useState<number | null>(null);
  const openCopy = (id: number) => navigate(`/library?workout=${id}`);

  const moveTo = (value: string) => {
    const plannedFor = fromDateInput(value);
    if (plannedFor === null) {
      return;
    }
    reschedule.mutate(
      { id: plan.id, plannedFor },
      { onError: (e) => showError('Failed to move the plan', e) }
    );
  };

  const saveNote = () =>
    setNote.mutate(
      { id: plan.id, note },
      { onError: (e) => showError('Failed to save the note', e) }
    );

  const copyToLibrary = (workoutId: number) =>
    copy.mutate(workoutId, {
      onSuccess: (workout) => {
        setCopiedId(workout.id);
        toaster.create({
          type: 'success',
          title: `${workout.name} is in the library`,
          action: { label: 'Open', onClick: () => openCopy(workout.id) },
        });
      },
      onError: (e) => showError('Failed to copy the workout to the library', e),
    });

  const deletePlan = () =>
    remove.mutate(plan.id, {
      onSuccess: onClose,
      onError: (e) => showError('Failed to delete the plan', e),
    });

  return (
    <>
      <Drawer.Header>
        <Stack gap={2}>
          <Drawer.Title>{plan.workoutName ?? DELETED_WORKOUT}</Drawer.Title>
          <Flex gap={2}>
            <StatusBadge status={status} />
            {plan.intervalsEventId !== null && (
              <Badge variant="outline" title="Kept in step with intervals.icu's calendar">
                <LuRefreshCw />
                intervals.icu
              </Badge>
            )}
          </Flex>
        </Stack>
      </Drawer.Header>
      <Drawer.Body>
        <Stack gap={6}>
          <Field.Root>
            <Field.Label>Day</Field.Label>
            <DateField
              value={toDateInput(plan.plannedFor)}
              disabled={reschedule.isPending}
              onChange={moveTo}
            />
          </Field.Root>
          <Field.Root>
            <Field.Label>Note</Field.Label>
            <Textarea
              value={note}
              autoresize
              onChange={(e) => setNoteDraft(e.currentTarget.value)}
            />
            <Button
              size="sm"
              variant="outline"
              marginTop={2}
              disabled={note === (plan.note ?? '')}
              loading={setNote.isPending}
              onClick={saveNote}>
              Save note
            </Button>
          </Field.Root>
          {plan.workoutBuiltIn && status !== 'done' && (
            <DurationSlider
              offered={plan.workoutBuiltIn.offeredMinutes}
              value={plan.workoutBuiltIn.minutes}
              disabled={setLength.isPending}
              onCommit={(minutes) =>
                setLength.mutate(
                  { id: plan.id, minutes },
                  { onError: (e) => showError('Failed to change the length', e) }
                )
              }
            />
          )}
          {plan.workoutId !== null && !plan.workoutInLibrary && (
            <Stack gap={2} alignItems="flex-start">
              <Heading as="h3" size="sm">
                Workout
              </Heading>
              <Text color="fg.muted" textStyle="sm">
                {plan.workoutBuiltIn
                  ? "This plan's workout is its own, made from a built-in one, and isn't in your library. A copy there can be planned again; this plan keeps its own."
                  : "This plan's workout came from intervals.icu and isn't in your library. A copy there can be planned again and edited; this plan keeps its own."}
              </Text>
              {copiedId === null ? (
                <Button
                  size="sm"
                  variant="outline"
                  loading={copy.isPending}
                  onClick={() => plan.workoutId !== null && copyToLibrary(plan.workoutId)}>
                  <LuLibrary /> Copy to library
                </Button>
              ) : (
                <Button size="sm" variant="outline" onClick={() => openCopy(copiedId)}>
                  <LuLibrary /> Open in library
                </Button>
              )}
            </Stack>
          )}
          {plan.rides.length > 0 && (
            <Stack gap={2}>
              <Heading as="h3" size="sm">
                Ridden
              </Heading>
              {plan.rides.map((ride) => (
                <Button
                  key={ride.id}
                  variant="outline"
                  justifyContent="space-between"
                  onClick={() => onSelect({ kind: 'ride', id: ride.id })}>
                  <Text>{formatDateTime(new Date(ride.startedAt), dateFormat)}</Text>
                  <Text color="fg.muted">{formatDuration(ride.workoutMs)}</Text>
                </Button>
              ))}
            </Stack>
          )}
        </Stack>
      </Drawer.Body>
      <Drawer.Footer>
        <ConfirmDelete
          title="Delete this plan?"
          description={
            plan.intervalsEventId === null
              ? 'The rides done for it stay in the calendar.'
              : "It is deleted from intervals.icu's calendar too. The rides done for it stay in the calendar."
          }
          onConfirm={deletePlan}>
          <Button variant="outline" colorPalette="red" loading={remove.isPending}>
            Delete
          </Button>
        </ConfirmDelete>
        <Button
          disabled={plan.workoutId === null}
          onClick={() => navigate(`/workout?plan=${plan.id}`)}>
          Ride
        </Button>
      </Drawer.Footer>
    </>
  );
};

/**
 * A ride another device recorded: its summary synced here, its chart, numbers and upload stay
 * on that device. How hard it felt syncs both ways.
 */
const RideElsewhere = ({
  ride,
  onClose,
}: {
  ride: CompletedWorkoutSummary;
  onClose: () => void;
}) => {
  const navigate = useNavigate();
  const dateFormat = useDateFormat();
  const remove = useDeleteCompletedWorkout();

  const deleteRide = () =>
    remove.mutate(ride.id, {
      onSuccess: onClose,
      onError: (e) => showError('Failed to delete the workout', e),
    });

  return (
    <>
      <Drawer.Header>
        <Stack gap={1}>
          <Drawer.Title>{ride.workoutName ?? DELETED_WORKOUT}</Drawer.Title>
          <Text textStyle="sm" color="fg.muted">
            {formatDateTime(new Date(ride.startedAt), dateFormat)} · {END_LABELS[ride.end]} ·{' '}
            {formatDuration(ride.workoutMs)}
          </Text>
        </Stack>
      </Drawer.Header>
      <Drawer.Body>
        <Stack gap={6}>
          <Text color="fg.muted">
            Recorded on another of your devices. Its chart and numbers, and its upload to
            intervals.icu, are there.
          </Text>
          <PerceivedEffortPicker ride={ride} />
        </Stack>
      </Drawer.Body>
      <Drawer.Footer>
        <ConfirmDelete
          title="Delete this ride?"
          description="It is deleted on every device that syncs, its recording too. The plan it was ridden for and the workout in your library stay."
          onConfirm={deleteRide}>
          <Button variant="outline" colorPalette="red" loading={remove.isPending}>
            Delete
          </Button>
        </ConfirmDelete>
        {ride.workoutId != null && (
          <Button onClick={() => navigate(`/workout?workout=${ride.workoutId}`)}>Ride again</Button>
        )}
      </Drawer.Footer>
    </>
  );
};

const RideDetails = ({ id, onClose }: { id: number; onClose: () => void }) => {
  const navigate = useNavigate();
  const dateFormat = useDateFormat();
  const { data: ride, error } = useCompletedWorkout(id);
  const remove = useDeleteCompletedWorkout();

  const deleteRide = () =>
    remove.mutate(id, {
      onSuccess: onClose,
      onError: (e) => showError('Failed to delete the workout', e),
    });

  return (
    <>
      <Drawer.Header>
        <Stack gap={1}>
          <Drawer.Title>{ride ? ride.workoutName ?? DELETED_WORKOUT : 'Ride'}</Drawer.Title>
          {ride && (
            <Text textStyle="sm" color="fg.muted">
              {formatDateTime(new Date(ride.startedAt), dateFormat)} · {END_LABELS[ride.end]}
            </Text>
          )}
        </Stack>
      </Drawer.Header>
      <Drawer.Body>
        {error && <Text color="fg.error">{errorMessage(error)}</Text>}
        {ride && (
          <Stack gap={6}>
            <RideUpload ride={ride} />
            <PerceivedEffortPicker ride={ride} />
            <RideStatsGrid ride={ride} />
            <RecordingChart series={ride.series} />
          </Stack>
        )}
      </Drawer.Body>
      <Drawer.Footer>
        <ConfirmDelete
          title="Delete this ride?"
          description="Its recording and stats are deleted for good."
          onConfirm={deleteRide}>
          <Button variant="outline" colorPalette="red" loading={remove.isPending}>
            Delete
          </Button>
        </ConfirmDelete>
        {ride?.workoutId != null && (
          <Button onClick={() => navigate(`/workout?workout=${ride.workoutId}`)}>Ride again</Button>
        )}
      </Drawer.Footer>
    </>
  );
};
