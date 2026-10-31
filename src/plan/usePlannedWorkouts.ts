import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { SelectedWorkout } from '@/workout/workoutLibrary.models';
import { PlannedWorkout } from './plan.models';

const PLANS_KEY = ['plannedWorkouts'];

/** The plans from `from` up to `to` (unix ms), the earliest first (`list_planned_workouts`). */
export const usePlannedWorkouts = (from: number, to: number) =>
  useQuery({
    queryKey: [...PLANS_KEY, from, to],
    queryFn: () => invoke<PlannedWorkout[]>('list_planned_workouts', { from, to }),
  });

/** A change to the plans, which reloads them afterwards, also when it failed. */
const usePlanMutation = <Variables, Result>(
  mutationFn: (variables: Variables) => Promise<Result>
) => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn,
    onSettled: () => queryClient.invalidateQueries({ queryKey: PLANS_KEY }),
  });
};

export const usePlanWorkout = () =>
  usePlanMutation(
    ({ workoutId, plannedFor, note }: { workoutId: number; plannedFor: number; note: string }) =>
      invoke<PlannedWorkout>('plan_workout', { workoutId, plannedFor, note: note || null })
  );

export const useReschedulePlannedWorkout = () =>
  usePlanMutation(({ id, plannedFor }: { id: number; plannedFor: number }) =>
    invoke<PlannedWorkout>('reschedule_planned_workout', { id, plannedFor })
  );

export const useDeletePlannedWorkout = () =>
  usePlanMutation((id: number) => invoke<void>('delete_planned_workout', { id }));

/** Makes a plan's workout the one `start_workout` runs, ridden for the plan. */
export const useSelectPlannedWorkout = () =>
  useMutation({
    mutationFn: (id: number) => invoke<SelectedWorkout>('select_planned_workout', { id }),
  });
