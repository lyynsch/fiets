import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { SelectedWorkout, WorkoutSummary } from './workoutLibrary.models';

const WORKOUTS_KEY = ['workouts'];

/** The workouts in the library, by name (`list_workouts`). */
export const useWorkouts = () =>
  useQuery({
    queryKey: WORKOUTS_KEY,
    queryFn: () => invoke<WorkoutSummary[]>('list_workouts'),
  });

/** A change to the library, which reloads the list afterwards, also when it failed. */
const useLibraryMutation = <Variables, Result>(
  mutationFn: (variables: Variables) => Promise<Result>
) => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn,
    onSettled: () => queryClient.invalidateQueries({ queryKey: WORKOUTS_KEY }),
  });
};

/** Adds a workout file, or finds the workout imported from it before. */
export const useImportWorkout = () =>
  useLibraryMutation((file: string) => invoke<WorkoutSummary>('import_workout', { file }));

export const useRenameWorkout = () =>
  useLibraryMutation(({ id, name }: { id: number; name: string }) =>
    invoke<WorkoutSummary>('rename_workout', { id, name })
  );

export const useDeleteWorkout = () =>
  useLibraryMutation((id: number) => invoke<void>('delete_workout', { id }));

/** Makes a workout the one `start_workout` runs, and returns it with its blocks. */
export const useSelectWorkout = () =>
  useMutation({
    mutationFn: (id: number) => invoke<SelectedWorkout>('select_workout', { id }),
  });
