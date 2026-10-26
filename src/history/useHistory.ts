import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { CompletedWorkoutDetail, CompletedWorkoutSummary } from './history.models';

const HISTORY_KEY = ['completedWorkouts'];

/** The completed workouts, the latest first (`list_completed_workouts`). */
export const useCompletedWorkouts = () =>
  useQuery({
    queryKey: HISTORY_KEY,
    queryFn: () => invoke<CompletedWorkoutSummary[]>('list_completed_workouts'),
  });

/** A completed workout with its series. It never changes, so it is fetched once. */
export const useCompletedWorkout = (id: number | null) =>
  useQuery({
    queryKey: [...HISTORY_KEY, id],
    queryFn: () => invoke<CompletedWorkoutDetail>('get_completed_workout', { id }),
    enabled: id !== null,
    staleTime: Infinity,
  });

/** Removes a completed workout, and reloads the list afterwards, also when it failed. */
export const useDeleteCompletedWorkout = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => invoke<void>('delete_completed_workout', { id }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: HISTORY_KEY }),
  });
};
