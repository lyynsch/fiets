import { useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { useTauriEvent } from '@/useTauriEvent';
import { WorkoutProgress } from './workoutProgress.models';

const WORKOUT_PROGRESS_KEY = ['workoutProgress'];

/**
 * The backend's workout progress, null before the first workout. Read once with
 * `get_workout_status`, then kept up to date by `workout_status` events (WORKOUT_STATUS in
 * src-tauri/src/app/events.rs), so pauses on the trainer and ends show up too.
 */
export const useWorkoutProgress = () => {
  const queryClient = useQueryClient();

  useTauriEvent<WorkoutProgress>('workout_status', (progress) => {
    queryClient.setQueryData(WORKOUT_PROGRESS_KEY, progress);
  });

  return useQuery({
    queryKey: WORKOUT_PROGRESS_KEY,
    queryFn: () => invoke<WorkoutProgress | null>('get_workout_status'),
    // The events keep it current.
    staleTime: Infinity,
  });
};
