import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { WORKOUTS_KEY } from '@/workout/useWorkoutLibrary';
import { WorkoutSummary } from '@/workout/workoutLibrary.models';
import { BuiltInWorkout } from './builtIn.models';

const BUILT_IN_KEY = ['builtInWorkouts'];

/**
 * Every built-in workout, easiest zone first, each at the length offered first
 * (`list_built_in_workouts`). They come with the app, so they never go stale.
 */
export const useBuiltInWorkouts = () =>
  useQuery({
    queryKey: BUILT_IN_KEY,
    queryFn: () => invoke<BuiltInWorkout[]>('list_built_in_workouts'),
    staleTime: Infinity,
  });

/**
 * A built-in workout made `minutes` long (`get_built_in_workout`). While another length loads,
 * the one before stays, so the drawer doesn't flash.
 */
export const useBuiltInWorkout = (builtInId: string | null, minutes: number | null) =>
  useQuery({
    queryKey: [...BUILT_IN_KEY, builtInId, minutes],
    queryFn: () => invoke<BuiltInWorkout>('get_built_in_workout', { builtInId, minutes }),
    enabled: builtInId !== null && minutes !== null,
    staleTime: Infinity,
    placeholderData: keepPreviousData,
  });

/** Adds a built-in workout at a length to the library (`save_built_in_workout`). */
export const useSaveBuiltInWorkout = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ builtInId, minutes }: { builtInId: string; minutes: number }) =>
      invoke<WorkoutSummary>('save_built_in_workout', { builtInId, minutes }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: WORKOUTS_KEY }),
  });
};
