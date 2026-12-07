import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { useTauriEvent } from '@/useTauriEvent';
import { SyncProvider, SyncStatus } from './sync.models';

const STATUS_KEY = ['syncStatus'];

/** Syncing with the other devices, kept current by `useFollowSync` */
export const useSyncStatus = () =>
  useQuery({
    queryKey: STATUS_KEY,
    queryFn: () => invoke<SyncStatus>('get_sync_status'),
    staleTime: Infinity,
  });

/**
 * Follows SYNC_STATUS app-wide: keeps the status current, and when another device's changes
 * were written here (a new `revision`) reloads everything, as the library, the plans and the
 * profile may all have changed.
 */
export const useFollowSync = () => {
  const queryClient = useQueryClient();
  useTauriEvent<SyncStatus>('sync_status', (status) => {
    const previous = queryClient.getQueryData<SyncStatus>(STATUS_KEY);
    queryClient.setQueryData(STATUS_KEY, status);
    if (previous && previous.revision !== status.revision) {
      void queryClient.invalidateQueries({
        predicate: (query) => query.queryKey[0] !== STATUS_KEY[0],
      });
    }
  });
};

interface Connect {
  provider: SyncProvider;
  /** The folder picked, for 'folder' */
  folder?: string;
}

/** Signs in in the browser, or uses the folder; settles once syncing is on, or wasn't turned on */
export const useConnectSync = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ provider, folder }: Connect) =>
      invoke<SyncStatus>('connect_sync', { provider, folder: folder ?? null }),
    onSuccess: (status) => queryClient.setQueryData(STATUS_KEY, status),
    onSettled: () => queryClient.invalidateQueries({ queryKey: STATUS_KEY }),
  });
};

/** A command that answers with the new status */
const useStatusMutation = <A>(command: string, args: (arg: A) => Record<string, unknown>) => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (arg: A) => invoke<SyncStatus>(command, args(arg)),
    onSuccess: (status) => queryClient.setQueryData(STATUS_KEY, status),
    onSettled: () => queryClient.invalidateQueries({ queryKey: STATUS_KEY }),
  });
};

export const useDisconnectSync = () => useStatusMutation<void>('disconnect_sync', () => ({}));

/** Names a device, on every device */
export const useRenameSyncDevice = () =>
  useStatusMutation('rename_sync_device', ({ id, name }: { id: string; name: string }) => ({
    id,
    name,
  }));

/** Removes another device from syncing: its files go, what it synced stays */
export const useRemoveSyncDevice = () =>
  useStatusMutation('remove_sync_device', (id: string) => ({ id }));

/** After connecting: keeps this device's profile (everywhere) or the synced one */
export const useKeepSyncProfile = () => {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (thisDevice: boolean) => invoke<SyncStatus>('keep_sync_profile', { thisDevice }),
    onSuccess: (status) => queryClient.setQueryData(STATUS_KEY, status),
    // The profile may have changed
    onSettled: () => queryClient.invalidateQueries(),
  });
};

export const useCancelConnectSync = () =>
  useMutation({ mutationFn: () => invoke<void>('cancel_connect_sync') });

export const useSyncNow = () => useMutation({ mutationFn: () => invoke<void>('sync_now') });
