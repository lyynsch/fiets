import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { useCallback } from 'react';
import { showError } from '@/errors';
import { SelectedWorkout, WorkoutDetail, WorkoutSummary } from './workoutLibrary.models';

const WORKOUTS_KEY = ['workouts'];

/** The workouts in the library, by name (`list_workouts`). */
export const useWorkouts = () =>
  useQuery({
    queryKey: WORKOUTS_KEY,
    queryFn: () => invoke<WorkoutSummary[]>('list_workouts'),
  });

/**
 * One library workout with its blocks (`get_workout`), without selecting it. Under the list's
 * key, so a change to the library reloads it too.
 */
export const useWorkout = (id: number | null) =>
  useQuery({
    queryKey: [...WORKOUTS_KEY, id],
    queryFn: () => invoke<WorkoutDetail>('get_workout', { id }),
    enabled: id !== null,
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

/**
 * Asks for a workout file and imports it. `onImported` gets the workout, also when the file was
 * imported before; a failure shows a toast.
 */
export const useImportWorkoutFile = (onImported: (workout: WorkoutSummary) => void) => {
  const { mutate, isPending } = useImportWorkout();

  const importFile = useCallback(async () => {
    const file = await open({
      title: 'Import a workout',
      multiple: false,
      filters: [{ name: 'Workout', extensions: ['zwo'] }],
    });
    if (file === null) {
      return;
    }
    mutate(file, {
      onSuccess: onImported,
      onError: (e) => showError('Failed to import the workout', e),
    });
  }, [mutate, onImported]);

  return { importFile, isPending };
};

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
