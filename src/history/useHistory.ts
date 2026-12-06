import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { CompletedWorkoutDetail, CompletedWorkoutSummary, PerceivedEffort } from './history.models';

/** Every query of the history. Plans list their rides, so the plans are reloaded with it. */
export const HISTORY_KEY = ['completedWorkouts'];
const PLANS_KEY = ['plannedWorkouts'];

/**
 * The completed workouts started from `from` up to `to` (unix ms, `to` excluded; left out: no
 * limit), the latest first (`list_completed_workouts`). A new range shows the previous one's
 * until it is loaded.
 */
export const useCompletedWorkouts = (from?: number, to?: number) =>
  useQuery({
    queryKey: [...HISTORY_KEY, 'list', from, to],
    queryFn: () => invoke<CompletedWorkoutSummary[]>('list_completed_workouts', { from, to }),
    placeholderData: keepPreviousData,
  });

/**
 * A completed workout with its series. Only its perceived effort changes, which reloads it, so
 * it is fetched once otherwise.
 */
export const useCompletedWorkout = (id: number | null) =>
  useQuery({
    queryKey: [...HISTORY_KEY, 'detail', id],
    queryFn: () => invoke<CompletedWorkoutDetail>('get_completed_workout', { id }),
    enabled: id !== null,
    staleTime: Infinity,
  });

/** How often `useCompletedWorkoutOfRecording` asks again until the record is saved */
const UNTIL_SAVED_MS = 500;

/**
 * The completed workout recorded as `recordingId` (a live recording's), once its record is
 * saved (`find_completed_workout`): null until then, asked again every half second. Null as
 * the id fetches nothing.
 */
export const useCompletedWorkoutOfRecording = (recordingId: string | null) =>
  useQuery({
    queryKey: [...HISTORY_KEY, 'recording', recordingId],
    queryFn: () => invoke<CompletedWorkoutDetail | null>('find_completed_workout', { recordingId }),
    enabled: recordingId !== null,
    refetchInterval: (query) => (query.state.data == null ? UNTIL_SAVED_MS : false),
    staleTime: Infinity,
  });

/** Removes a completed workout, and reloads the lists afterwards, also when it failed. */
export const useDeleteCompletedWorkout = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => invoke<void>('delete_completed_workout', { id }),
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: HISTORY_KEY }),
        queryClient.invalidateQueries({ queryKey: PLANS_KEY }),
      ]),
  });
};

/**
 * Sets how hard the rider found a ride, or clears it with null (`set_perceived_effort`), and
 * reloads the history afterwards, also when it failed.
 */
export const useSetPerceivedEffort = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, effort }: { id: number; effort: PerceivedEffort | null }) =>
      invoke<void>('set_perceived_effort', { id, effort }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: HISTORY_KEY }),
  });
};
