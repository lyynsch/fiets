import {
  Badge,
  Box,
  Button,
  Field,
  Flex,
  Heading,
  IconButton,
  Input,
  NativeSelect,
  Text,
} from '@chakra-ui/react';
import { useMemo, useState } from 'react';
import { LuTrash2 } from 'react-icons/lu';
import { useNavigate } from 'react-router-dom';
import { errorMessage, showError } from '@/errors';
import { useWorkouts } from '@/workout/useWorkoutLibrary';
import {
  PlannedWorkout,
  PlanStatus,
  fromDateInput,
  planStatus,
  startOfDay,
  toDateInput,
} from './plan.models';
import {
  useDeletePlannedWorkout,
  usePlannedWorkouts,
  usePlanWorkout,
  useReschedulePlannedWorkout,
} from './usePlannedWorkouts';

/** How far back and ahead the page shows plans, in days */
const DAYS_BACK = 7;
const DAYS_AHEAD = 28;

const STATUS_LABELS: Record<PlanStatus, string> = {
  done: 'Done',
  missed: 'Missed',
  planned: 'Planned',
};

/**
 * The plans of the last week and the next four: plan a library workout for a day, move or
 * delete a plan, and ride one.
 */
export const PlanPage = () => {
  // Fixed while the page is open, so the query key stays the same.
  const [today] = useState(() => startOfDay(new Date()));
  const { data: plans, error } = usePlannedWorkouts(
    startOfDay(new Date(today), -DAYS_BACK),
    startOfDay(new Date(today), DAYS_AHEAD + 1)
  );

  return (
    <Flex direction="column" rowGap={6}>
      <Heading>Plan</Heading>
      <PlanForm today={today} />
      {error && <Text color="fg.error">{errorMessage(error)}</Text>}
      {plans?.length === 0 && <Text>Nothing planned.</Text>}
      <Flex direction="column" rowGap={1}>
        {plans?.map((plan) => <PlanItem key={plan.id} plan={plan} today={today} />)}
      </Flex>
    </Flex>
  );
};

const PlanForm = ({ today }: { today: number }) => {
  const workouts = useWorkouts();
  const planWorkout = usePlanWorkout();
  const [workoutId, setWorkoutId] = useState('');
  const [day, setDay] = useState(() => toDateInput(today));
  const [note, setNote] = useState('');
  const plannedFor = useMemo(() => fromDateInput(day), [day]);

  const submit = () => {
    if (workoutId === '' || plannedFor === null) {
      return;
    }
    planWorkout.mutate(
      { workoutId: Number(workoutId), plannedFor, note },
      {
        onSuccess: () => setNote(''),
        onError: (e) => showError('Failed to plan the workout', e),
      }
    );
  };

  return (
    <Flex columnGap={4} alignItems="end" wrap="wrap">
      <Field.Root width="16rem">
        <Field.Label>Workout</Field.Label>
        <NativeSelect.Root>
          <NativeSelect.Field
            placeholder="Choose a workout"
            value={workoutId}
            onChange={(e) => setWorkoutId(e.currentTarget.value)}>
            {workouts.data?.map((workout) => (
              <option key={workout.id} value={workout.id}>
                {workout.name}
              </option>
            ))}
          </NativeSelect.Field>
          <NativeSelect.Indicator />
        </NativeSelect.Root>
      </Field.Root>
      <Field.Root width="10rem">
        <Field.Label>Day</Field.Label>
        <Input type="date" value={day} onChange={(e) => setDay(e.currentTarget.value)} />
      </Field.Root>
      <Field.Root width="16rem">
        <Field.Label>Note</Field.Label>
        <Input value={note} onChange={(e) => setNote(e.currentTarget.value)} />
      </Field.Root>
      <Box>
        <Button
          onClick={submit}
          disabled={workoutId === '' || plannedFor === null}
          loading={planWorkout.isPending}>
          Plan
        </Button>
      </Box>
    </Flex>
  );
};

const PlanItem = ({ plan, today }: { plan: PlannedWorkout; today: number }) => {
  const navigate = useNavigate();
  const reschedule = useReschedulePlannedWorkout();
  const remove = useDeletePlannedWorkout();
  const status = planStatus(plan, today);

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

  return (
    <Flex columnGap={4} alignItems="center" paddingX={2}>
      <Input
        type="date"
        width="10rem"
        value={toDateInput(plan.plannedFor)}
        disabled={reschedule.isPending}
        onChange={(e) => moveTo(e.currentTarget.value)}
      />
      <Text>{plan.workoutName ?? 'Deleted workout'}</Text>
      <Text flex={1} color="fg.muted">
        {plan.note}
      </Text>
      <Badge>{STATUS_LABELS[status]}</Badge>
      <Button
        size="sm"
        disabled={plan.workoutId === null}
        onClick={() => navigate(`/workout?plan=${plan.id}`)}>
        Ride
      </Button>
      <IconButton
        aria-label="Delete"
        size="sm"
        variant="ghost"
        disabled={remove.isPending}
        onClick={() =>
          remove.mutate(plan.id, {
            onError: (e) => showError('Failed to delete the plan', e),
          })
        }>
        <LuTrash2 />
      </IconButton>
    </Flex>
  );
};
