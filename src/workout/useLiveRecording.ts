import { useRef } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { useTauriEvent } from '@/useTauriEvent';
import { applyUpdate, catchUp, LiveRecording, RecordingUpdate } from './liveRecording.models';

const LIVE_RECORDING_KEY = ['liveRecording'];

/**
 * The running workout's recording as it grows, null while none records. Listens to
 * `recording_update` (RECORDING_UPDATE in src-tauri/src/app/events.rs) from mount, fetches the
 * snapshot (`get_live_recording`), and appends each update after its `lastSeq`. A gap in `seq`
 * or a new recording fetches the snapshot again. Updates that come while it is fetched are
 * kept and applied after it, so a fetch is never cancelled by the next update.
 */
export const useLiveRecording = () => {
  const queryClient = useQueryClient();
  // Set while the snapshot is fetched: the updates that came meanwhile.
  const pending = useRef<RecordingUpdate[] | null>(null);
  const refetch = () =>
    queryClient.invalidateQueries({ queryKey: LIVE_RECORDING_KEY }, { cancelRefetch: false });

  useTauriEvent<RecordingUpdate>('recording_update', (update) => {
    if (pending.current) {
      pending.current.push(update);
      return;
    }
    const current = queryClient.getQueryData<LiveRecording | null>(LIVE_RECORDING_KEY);
    const applied = current ? applyUpdate(current, update) : 'refetch';
    if (applied === 'refetch') {
      refetch();
    } else if (applied !== 'skip') {
      queryClient.setQueryData(LIVE_RECORDING_KEY, applied);
    }
  });

  return useQuery({
    queryKey: LIVE_RECORDING_KEY,
    queryFn: async () => {
      pending.current = [];
      try {
        const snapshot = await invoke<LiveRecording | null>('get_live_recording');
        if (!snapshot) {
          return null;
        }
        const caughtUp = catchUp(snapshot, pending.current);
        if (caughtUp.refetch) {
          // After this fetch has ended, or the refetch would join it.
          setTimeout(refetch, 0);
        }
        return caughtUp.recording;
      } finally {
        pending.current = null;
      }
    },
    // The updates keep it current.
    staleTime: Infinity,
  });
};
