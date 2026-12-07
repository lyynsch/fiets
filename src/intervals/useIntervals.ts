import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { HISTORY_KEY } from '@/history/useHistory';
import { PLANS_KEY } from '@/plan/usePlannedWorkouts';
import { useTauriEvent } from '@/useTauriEvent';
import { IntervalsStatus } from './intervals.models';

const STATUS_KEY = ['intervalsStatus'];

/** The connection to intervals.icu, kept current by `useFollowIntervals` */
export const useIntervalsStatus = () =>
  useQuery({
    queryKey: STATUS_KEY,
    queryFn: () => invoke<IntervalsStatus>('get_intervals_status'),
    staleTime: Infinity,
  });

/**
 * Follows INTERVALS_STATUS app-wide: keeps the status current, and reloads the plans and the
 * history when a sync changed them (a new `revision`), whatever page is open.
 */
export const useFollowIntervals = () => {
  const queryClient = useQueryClient();
  useTauriEvent<IntervalsStatus>('intervals_status', (status) => {
    const previous = queryClient.getQueryData<IntervalsStatus>(STATUS_KEY);
    queryClient.setQueryData(STATUS_KEY, status);
    if (previous?.revision !== status.revision) {
      void queryClient.invalidateQueries({ queryKey: PLANS_KEY });
      void queryClient.invalidateQueries({ queryKey: HISTORY_KEY });
    }
  });
};

/** A command that answers with the new status */
const useStatusMutation = (command: string) => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => invoke<IntervalsStatus>(command),
    onSuccess: (status) => queryClient.setQueryData(STATUS_KEY, status),
    onSettled: () => queryClient.invalidateQueries({ queryKey: STATUS_KEY }),
  });
};

/**
 * Signs in in the browser; settles once the rider allowed Fiets, refused, or gave up. Another
 * athlete than the plans are linked to rejects as `anotherAthlete`, unless `replace`.
 */
export const useConnectIntervals = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ replace }: { replace: boolean }) =>
      invoke<IntervalsStatus>('connect_intervals', { replace }),
    onSuccess: (status) => queryClient.setQueryData(STATUS_KEY, status),
    onSettled: () => queryClient.invalidateQueries({ queryKey: STATUS_KEY }),
  });
};

export const useDisconnectIntervals = () => useStatusMutation('disconnect_intervals');

export const useCancelConnectIntervals = () =>
  useMutation({ mutationFn: () => invoke<void>('cancel_connect_intervals') });

export const useSyncIntervals = () =>
  useMutation({ mutationFn: () => invoke<void>('sync_intervals') });

/** Uploads a ride soon: one ridden before connecting, or one that failed */
export const useUploadRide = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: number) => invoke<void>('upload_completed_workout', { id }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: HISTORY_KEY }),
  });
};
