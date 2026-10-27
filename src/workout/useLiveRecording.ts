import { useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { useTauriEvent } from '@/useTauriEvent';
import { applyUpdate, LiveRecording, RecordingUpdate } from './liveRecording.models';

const LIVE_RECORDING_KEY = ['liveRecording'];

/**
 * The running workout's recording as it grows, null while none records. Listens to
 * `recording_update` (RECORDING_UPDATE in src-tauri/src/app/events.rs) from mount, fetches the
 * snapshot (`get_live_recording`), and appends each update after its `lastSeq`. A gap in `seq`
 * or a new recording fetches the snapshot again.
 */
export const useLiveRecording = () => {
  const queryClient = useQueryClient();

  useTauriEvent<RecordingUpdate>('recording_update', (update) => {
    const current = queryClient.getQueryData<LiveRecording | null>(LIVE_RECORDING_KEY);
    const applied = current ? applyUpdate(current, update) : 'refetch';
    if (applied === 'refetch') {
      queryClient.invalidateQueries({ queryKey: LIVE_RECORDING_KEY });
    } else if (applied !== 'skip') {
      queryClient.setQueryData(LIVE_RECORDING_KEY, applied);
    }
  });

  return useQuery({
    queryKey: LIVE_RECORDING_KEY,
    queryFn: () => invoke<LiveRecording | null>('get_live_recording'),
    // The updates keep it current.
    staleTime: Infinity,
  });
};
