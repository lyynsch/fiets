import {
  Button,
  CloseButton,
  Drawer,
  Field,
  Flex,
  Heading,
  Input,
  Portal,
  SimpleGrid,
  Stack,
  Stat,
  Text,
  Textarea,
} from '@chakra-ui/react';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { ConfirmDelete } from '@/components/ConfirmDelete';
import { errorMessage, showError } from '@/errors';
import { RideStats, WorkoutEnd } from '@/history/history.models';
import { useCompletedWorkout, useDeleteCompletedWorkout } from '@/history/useHistory';
import { fromDateInput, toDateInput } from '@/plan/plan.models';
import {
  useDeletePlannedWorkout,
  useReschedulePlannedWorkout,
  useSetPlannedWorkoutNote,
} from '@/plan/usePlannedWorkouts';
import { RecordingChart } from '@/workout/RecordingChart';
import { CalendarEntry, DELETED_WORKOUT, EntrySelection, formatDuration } from './calendar.models';
import { StatusBadge } from './EntryStatus';

type PlanEntry = Extract<CalendarEntry, { kind: 'plan' }>;

interface EntryDrawerProps {
  selection: EntrySelection | null;
  /** The selected plan, if a plan is selected and still there */
  plan: PlanEntry | undefined;
  onSelect: (selection: EntrySelection) => void;
  onClose: () => void;
}

/** The selected entry's details at the side: a plan to ride, move or note, or a ride's stats. */
export const EntryDrawer = ({ selection, plan, onSelect, onClose }: EntryDrawerProps) => (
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
          {selection?.kind === 'ride' && (
            <RideDetails key={selection.id} id={selection.id} onClose={onClose} />
          )}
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
  const navigate = useNavigate();
  const reschedule = useReschedulePlannedWorkout();
  const setNote = useSetPlannedWorkoutNote();
  const remove = useDeletePlannedWorkout();
  const [note, setNoteDraft] = useState(plan.note ?? '');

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
          <Flex>
            <StatusBadge status={status} />
          </Flex>
        </Stack>
      </Drawer.Header>
      <Drawer.Body>
        <Stack gap={6}>
          <Field.Root>
            <Field.Label>Day</Field.Label>
            <Input
              type="date"
              value={toDateInput(plan.plannedFor)}
              disabled={reschedule.isPending}
              onChange={(e) => moveTo(e.currentTarget.value)}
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
                  <Text>{new Date(ride.startedAt).toLocaleString()}</Text>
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
          description="The rides done for it stay in the calendar."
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

const END_LABELS: Record<WorkoutEnd, string> = {
  finished: 'Finished',
  stopped: 'Stopped',
  recovered: 'Recovered',
};

const RideDetails = ({ id, onClose }: { id: number; onClose: () => void }) => {
  const navigate = useNavigate();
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
              {new Date(ride.startedAt).toLocaleString()} · {END_LABELS[ride.end]}
            </Text>
          )}
        </Stack>
      </Drawer.Header>
      <Drawer.Body>
        {error && <Text color="fg.error">{errorMessage(error)}</Text>}
        {ride && (
          <Stack gap={6}>
            <SimpleGrid columns={{ base: 2, md: 3 }} gap={4}>
              <StatItem label="Time" value={formatDuration(ride.workoutMs)} />
              <StatItem label="Paused" value={formatDuration(ride.pausedMs)} />
              <StatItem label="FTP" value={ride.ftp} unit="W" />
              {statItems(ride.stats).map((item) => (
                <StatItem key={item.label} {...item} />
              ))}
            </SimpleGrid>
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

interface StatItemProps {
  label: string;
  value: string | number;
  unit?: string;
}

const StatItem = ({ label, value, unit }: StatItemProps) => (
  <Stat.Root size="sm">
    <Stat.Label>{label}</Stat.Label>
    <Stat.ValueText>
      {value}
      {unit && <Stat.ValueUnit>{unit}</Stat.ValueUnit>}
    </Stat.ValueText>
  </Stat.Root>
);

/** The stats the devices sent */
const statItems = (stats: RideStats): StatItemProps[] => {
  const round = (value: number, digits = 0) => value.toFixed(digits);
  const items: (StatItemProps | false)[] = [
    stats.distanceM !== null && {
      label: 'Distance',
      value: (stats.distanceM / 1000).toFixed(1),
      unit: 'km',
    },
    stats.averagePowerW !== null && {
      label: 'Avg power',
      value: round(stats.averagePowerW),
      unit: 'W',
    },
    stats.normalizedPowerW !== null && {
      label: 'Normalized power',
      value: round(stats.normalizedPowerW),
      unit: 'W',
    },
    stats.maxPowerW !== null && { label: 'Max power', value: stats.maxPowerW, unit: 'W' },
    stats.intensityFactor !== null && {
      label: 'Intensity factor',
      value: round(stats.intensityFactor, 2),
    },
    stats.trainingStressScore !== null && {
      label: 'TSS',
      value: round(stats.trainingStressScore),
    },
    stats.workKj !== null && { label: 'Work', value: round(stats.workKj), unit: 'kJ' },
    stats.averageHeartRateBpm !== null && {
      label: 'Avg heart rate',
      value: round(stats.averageHeartRateBpm),
      unit: 'bpm',
    },
    stats.maxHeartRateBpm !== null && {
      label: 'Max heart rate',
      value: stats.maxHeartRateBpm,
      unit: 'bpm',
    },
    stats.averageCadenceRpm !== null && {
      label: 'Avg cadence',
      value: round(stats.averageCadenceRpm),
      unit: 'rpm',
    },
  ];
  return items.filter((item): item is StatItemProps => item !== false);
};
