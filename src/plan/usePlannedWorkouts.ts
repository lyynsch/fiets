import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { HISTORY_KEY } from '@/history/useHistory';
import { SELECTED_WORKOUT_KEY } from '@/workout/useWorkoutLibrary';
import { SelectedWorkout } from '@/workout/workoutLibrary.models';
import { PlannedWorkout } from './plan.models';

export const PLANS_KEY = ['plannedWorkouts'];

/**
 * The plans from `from` up to `to` (unix ms), the earliest first (`list_planned_workouts`). A
 * new range shows the previous one's until it is loaded.
 */
export const usePlannedWorkouts = (from: number, to: number) =>
  useQuery({
    queryKey: [...PLANS_KEY, from, to],
    queryFn: () => invoke<PlannedWorkout[]>('list_planned_workouts', { from, to }),
    placeholderData: keepPreviousData,
  });

/**
 * A change to the plans, which reloads them afterwards, also when it failed. The history too:
 * a ride whose plan is deleted is one without a plan from then on.
 */
const usePlanMutation = <Variables, Result>(
  mutationFn: (variables: Variables) => Promise<Result>,
  onMutate?: (variables: Variables) => Promise<void>
) => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn,
    onMutate,
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: PLANS_KEY }),
        queryClient.invalidateQueries({ queryKey: HISTORY_KEY }),
      ]),
  });
};

export const usePlanWorkout = () =>
  usePlanMutation(
    ({ workoutId, plannedFor, note }: { workoutId: number; plannedFor: number; note: string }) =>
      invoke<PlannedWorkout>('plan_workout', { workoutId, plannedFor, note: note || null })
  );

/** Plans a built-in workout at a length, as the plan's own (`plan_built_in_workout`). */
export const usePlanBuiltInWorkout = () =>
  usePlanMutation(
    ({
      builtInId,
      minutes,
      plannedFor,
      note,
    }: {
      builtInId: string;
      minutes: number;
      plannedFor: number;
      note: string;
    }) =>
      invoke<PlannedWorkout>('plan_built_in_workout', {
        builtInId,
        minutes,
        plannedFor,
        note: note || null,
      })
  );

/**
 * Makes a plan's workout from a built-in one again at another length
 * (`set_planned_workout_length`). A library workout stays; the plan gets its own.
 */
export const useSetPlannedWorkoutLength = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, minutes }: { id: number; minutes: number }) =>
      invoke<PlannedWorkout>('set_planned_workout_length', { id, minutes }),
    // The plans, and their workouts' profiles under the library's key.
    onSettled: () => queryClient.invalidateQueries(),
  });
};

/**
 * Shows the plan on its new day at once, so a plan dropped on another day doesn't jump back until
 * the plans are loaded again; the reload after a failure puts it back.
 */
export const useReschedulePlannedWorkout = () => {
  const queryClient = useQueryClient();
  return usePlanMutation(
    ({ id, plannedFor }: { id: number; plannedFor: number }) =>
      invoke<PlannedWorkout>('reschedule_planned_workout', { id, plannedFor }),
    async ({ id, plannedFor }) => {
      await queryClient.cancelQueries({ queryKey: PLANS_KEY });
      queryClient.setQueriesData<PlannedWorkout[]>({ queryKey: PLANS_KEY }, (plans) =>
        plans?.map((plan) => (plan.id === id ? { ...plan, plannedFor } : plan))
      );
    }
  );
};

/** An empty note removes it. */
export const useSetPlannedWorkoutNote = () =>
  usePlanMutation(({ id, note }: { id: number; note: string }) =>
    invoke<PlannedWorkout>('set_planned_workout_note', { id, note: note || null })
  );

export const useDeletePlannedWorkout = () =>
  usePlanMutation((id: number) => invoke<void>('delete_planned_workout', { id }));

/** Makes a plan's workout the one `start_workout` runs, ridden for the plan. */
export const useSelectPlannedWorkout = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => invoke<SelectedWorkout>('select_planned_workout', { id }),
    onSuccess: (selected) => queryClient.setQueryData(SELECTED_WORKOUT_KEY, selected),
  });
};
