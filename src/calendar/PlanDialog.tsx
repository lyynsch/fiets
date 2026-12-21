import {
  Button,
  CloseButton,
  Dialog,
  Field,
  Input,
  NativeSelect,
  Portal,
  Stack,
  Text,
} from '@chakra-ui/react';
import { useMemo, useState } from 'react';
import { DateField } from '@/components/DateField';
import { showError } from '@/errors';
import { fromDateInput, toDateInput } from '@/plan/plan.models';
import { usePlanBuiltInWorkout, usePlanWorkout } from '@/plan/usePlannedWorkouts';
import type { BuiltInChoice } from '@/library/BuiltInDrawer';
import { formatMinutes } from '@/library/builtIn.models';
import { useWorkouts } from '@/workout/useWorkoutLibrary';

interface PlanDialogProps {
  /** The day the form starts with; null: closed */
  day: number | null;
  /** The library workout the form starts with, if any */
  workoutId?: number;
  /** A built-in workout at a length to plan instead of a library one */
  builtIn?: BuiltInChoice;
  onClose: () => void;
}

/** Plans a library workout, or a built-in one at a length, for a day. */
export const PlanDialog = ({ day, workoutId, builtIn, onClose }: PlanDialogProps) => (
  <Dialog.Root open={day !== null} onOpenChange={(e) => !e.open && onClose()}>
    <Portal>
      <Dialog.Backdrop />
      <Dialog.Positioner>
        <Dialog.Content>
          {day !== null && (
            <PlanForm
              key={day}
              initialDay={day}
              initialWorkoutId={workoutId}
              builtIn={builtIn}
              onDone={onClose}
            />
          )}
          <Dialog.CloseTrigger asChild>
            <CloseButton size="sm" />
          </Dialog.CloseTrigger>
        </Dialog.Content>
      </Dialog.Positioner>
    </Portal>
  </Dialog.Root>
);

interface PlanFormProps {
  initialDay: number;
  initialWorkoutId: number | undefined;
  builtIn: BuiltInChoice | undefined;
  onDone: () => void;
}

const PlanForm = ({ initialDay, initialWorkoutId, builtIn, onDone }: PlanFormProps) => {
  const workouts = useWorkouts();
  const planWorkout = usePlanWorkout();
  const planBuiltIn = usePlanBuiltInWorkout();
  const [workoutId, setWorkoutId] = useState(initialWorkoutId?.toString() ?? '');
  const [day, setDay] = useState(() => toDateInput(initialDay));
  const [note, setNote] = useState('');
  const plannedFor = useMemo(() => fromDateInput(day), [day]);
  const canPlan = (builtIn !== undefined || workoutId !== '') && plannedFor !== null;

  const submit = () => {
    if (!canPlan) {
      return;
    }
    const done = {
      onSuccess: onDone,
      onError: (e: unknown) => showError('Failed to plan the workout', e),
    };
    if (builtIn) {
      planBuiltIn.mutate({ ...builtIn, plannedFor, note }, done);
    } else {
      planWorkout.mutate({ workoutId: Number(workoutId), plannedFor, note }, done);
    }
  };

  return (
    <>
      <Dialog.Header>
        <Dialog.Title>Plan a workout</Dialog.Title>
      </Dialog.Header>
      <Dialog.Body>
        <Stack gap={4}>
          {builtIn ? (
            <Field.Root>
              <Field.Label>Workout</Field.Label>
              <Text>
                {builtIn.name}, {formatMinutes(builtIn.minutes)}
              </Text>
            </Field.Root>
          ) : (
            <Field.Root required>
              <Field.Label>
                Workout <Field.RequiredIndicator />
              </Field.Label>
              <NativeSelect.Root>
                <NativeSelect.Field
                  placeholder="Select a workout"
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
              {workouts.data?.length === 0 && (
                <Field.HelperText>Import a workout in the library first.</Field.HelperText>
              )}
            </Field.Root>
          )}
          <Field.Root required invalid={plannedFor === null}>
            <Field.Label>
              Day <Field.RequiredIndicator />
            </Field.Label>
            <DateField value={day} onChange={setDay} />
          </Field.Root>
          <Field.Root>
            <Field.Label>Note</Field.Label>
            <Input value={note} onChange={(e) => setNote(e.currentTarget.value)} />
          </Field.Root>
        </Stack>
      </Dialog.Body>
      <Dialog.Footer>
        <Dialog.ActionTrigger asChild>
          <Button variant="outline">Cancel</Button>
        </Dialog.ActionTrigger>
        <Button
          onClick={submit}
          disabled={!canPlan}
          loading={planWorkout.isPending || planBuiltIn.isPending}>
          Plan
        </Button>
      </Dialog.Footer>
    </>
  );
};
