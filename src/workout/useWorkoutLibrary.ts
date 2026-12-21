import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { useCallback } from 'react';
import { showError } from '@/errors';
import { WorkoutBlock, toBlockDto } from './workoutBlocks.models';
import {
  Cue,
  SelectedWorkout,
  WorkoutCategory,
  WorkoutDetail,
  WorkoutSummary,
} from './workoutLibrary.models';

export const WORKOUTS_KEY = ['workouts'];

/** What the editor saves */
interface EditedWorkout {
  name: string;
  blocks: WorkoutBlock[];
  /** Each in the block at its index in `blocks` */
  cues: Cue[];
  category: WorkoutCategory | null;
  tags: string[];
}

const editedArgs = ({ name, blocks, cues, category, tags }: EditedWorkout) => ({
  name,
  blocks: blocks.map(toBlockDto),
  cues,
  category,
  tags,
});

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

/** The workout files `import_workout` reads; it tells them apart by their content. */
const WORKOUT_FILE_EXTENSIONS = ['zwo', 'mrc', 'erg', 'fit'].flatMap((ext) => [
  ext,
  ext.toUpperCase(),
]);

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
      // Upper case too: Linux file dialogs match case, and Garmin names its files .FIT.
      filters: [{ name: 'Workout', extensions: WORKOUT_FILE_EXTENSIONS }],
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

/** Adds a workout made in the editor (`create_workout`). */
export const useCreateWorkout = () =>
  useLibraryMutation((workout: EditedWorkout) =>
    invoke<WorkoutSummary>('create_workout', editedArgs(workout))
  );

/** Replaces a library workout's name, blocks, cues, category and tags (`update_workout`). */
export const useUpdateWorkout = () =>
  useLibraryMutation(({ id, ...workout }: EditedWorkout & { id: number }) =>
    invoke<WorkoutSummary>('update_workout', { id, ...editedArgs(workout) })
  );

/**
 * Adds a copy of a workout to the library (`copy_workout_to_library`): a plan's own workout
 * from intervals.icu. The plan keeps its own.
 */
export const useCopyWorkoutToLibrary = () =>
  useLibraryMutation((id: number) => invoke<WorkoutSummary>('copy_workout_to_library', { id }));

/**
 * Makes a library workout from a built-in one again at another length (`set_workout_length`):
 * a new workout for it, its name and labels kept. Its plans ride the new one.
 */
export const useSetWorkoutLength = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ id, minutes }: { id: number; minutes: number }) =>
      invoke<WorkoutDetail>('set_workout_length', { id, minutes }),
    onSuccess: (workout) => queryClient.setQueryData([...WORKOUTS_KEY, workout.id], workout),
    // Its plans' profiles and durations change too.
    onSettled: () => queryClient.invalidateQueries(),
  });
};

export const useDeleteWorkout = () =>
  useLibraryMutation((id: number) => invoke<void>('delete_workout', { id }));

export const SELECTED_WORKOUT_KEY = ['selectedWorkout'];

/**
 * The workout `start_workout` runs, null before one is selected (`get_selected_workout`).
 * While a workout runs, the one being ridden. The select mutations keep it up to date.
 */
export const useSelectedWorkout = () =>
  useQuery({
    queryKey: SELECTED_WORKOUT_KEY,
    queryFn: () => invoke<SelectedWorkout | null>('get_selected_workout'),
    staleTime: Infinity,
  });

/** Makes a workout the one `start_workout` runs, and returns it with its blocks. */
export const useSelectWorkout = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => invoke<SelectedWorkout>('select_workout', { id }),
    onSuccess: (selected) => queryClient.setQueryData(SELECTED_WORKOUT_KEY, selected),
  });
};

/**
 * Makes a built-in workout at a length the one `start_workout` runs, without saving it to the
 * library (`select_built_in_workout`).
 */
export const useSelectBuiltInWorkout = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ builtInId, minutes }: { builtInId: string; minutes: number }) =>
      invoke<SelectedWorkout>('select_built_in_workout', { builtInId, minutes }),
    onSuccess: (selected) => queryClient.setQueryData(SELECTED_WORKOUT_KEY, selected),
  });
};
