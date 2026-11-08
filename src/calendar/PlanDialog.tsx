import {
  Button,
  CloseButton,
  Dialog,
  Field,
  Input,
  NativeSelect,
  Portal,
  Stack,
} from '@chakra-ui/react';
import { useMemo, useState } from 'react';
import { DateField } from '@/components/DateField';
import { showError } from '@/errors';
import { fromDateInput, toDateInput } from '@/plan/plan.models';
import { usePlanWorkout } from '@/plan/usePlannedWorkouts';
import { useWorkouts } from '@/workout/useWorkoutLibrary';

interface PlanDialogProps {
  /** The day the form starts with; null: closed */
  day: number | null;
  /** The library workout the form starts with, if any */
  workoutId?: number;
  onClose: () => void;
}

/** Plans a library workout for a day. */
export const PlanDialog = ({ day, workoutId, onClose }: PlanDialogProps) => (
  <Dialog.Root open={day !== null} onOpenChange={(e) => !e.open && onClose()}>
    <Portal>
      <Dialog.Backdrop />
      <Dialog.Positioner>
        <Dialog.Content>
          {day !== null && (
            <PlanForm key={day} initialDay={day} initialWorkoutId={workoutId} onDone={onClose} />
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
  onDone: () => void;
}

const PlanForm = ({ initialDay, initialWorkoutId, onDone }: PlanFormProps) => {
  const workouts = useWorkouts();
  const planWorkout = usePlanWorkout();
  const [workoutId, setWorkoutId] = useState(initialWorkoutId?.toString() ?? '');
  const [day, setDay] = useState(() => toDateInput(initialDay));
  const [note, setNote] = useState('');
  const plannedFor = useMemo(() => fromDateInput(day), [day]);
  const canPlan = workoutId !== '' && plannedFor !== null;

  const submit = () => {
    if (!canPlan) {
      return;
    }
    planWorkout.mutate(
      { workoutId: Number(workoutId), plannedFor, note },
      {
        onSuccess: onDone,
        onError: (e) => showError('Failed to plan the workout', e),
      }
    );
  };

  return (
    <>
      <Dialog.Header>
        <Dialog.Title>Plan a workout</Dialog.Title>
      </Dialog.Header>
      <Dialog.Body>
        <Stack gap={4}>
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
        <Button onClick={submit} disabled={!canPlan} loading={planWorkout.isPending}>
          Plan
        </Button>
      </Dialog.Footer>
    </>
  );
};
