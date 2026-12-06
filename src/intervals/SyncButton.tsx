import { Button } from '@chakra-ui/react';
import { LuRefreshCw } from 'react-icons/lu';
import { showError } from '@/errors';
import { useIntervalsStatus, useSyncIntervals } from './useIntervals';

/**
 * Syncs the plans with intervals.icu now. Shown only while connected, and while the access
 * still works (the profile's card asks to connect again otherwise).
 */
export const SyncButton = () => {
  const { data: status } = useIntervalsStatus();
  const sync = useSyncIntervals();

  if (!status?.account || status.needsReconnect) {
    return null;
  }
  return (
    <Button
      variant="outline"
      loading={status.syncing || sync.isPending}
      loadingText="Syncing"
      onClick={() => sync.mutate(undefined, { onError: (e) => showError('Could not sync', e) })}>
      <LuRefreshCw /> Sync
    </Button>
  );
};
