import { Button, HStack, Spinner, Stack, Text } from '@chakra-ui/react';
import { ReactNode } from 'react';
import { LuRefreshCw } from 'react-icons/lu';
import { errorMessage, showError } from '@/errors';
import { formatDateTime } from '@/profile/profile.models';
import { useDateFormat } from '@/profile/useUserProfile';
import { notRunnableText } from './intervals.models';
import {
  useCancelConnectIntervals,
  useConnectIntervals,
  useDisconnectIntervals,
  useIntervalsStatus,
  useSyncIntervals,
} from './useIntervals';

/**
 * The intervals.icu connection, for the profile: connect (in the browser), whose account, the
 * last sync, sync now and disconnect.
 */
export const IntervalsConnection = () => {
  const { data: status, error } = useIntervalsStatus();
  const dateFormat = useDateFormat();
  const connect = useConnectIntervals();
  const cancel = useCancelConnectIntervals();
  const disconnect = useDisconnectIntervals();
  const sync = useSyncIntervals();

  const startConnecting = () =>
    connect.mutate(undefined, {
      onError: (e) => showError('Fliets was not connected to intervals.icu', e),
    });

  if (error) {
    return (
      <Row>
        <Text color="fg.error">{errorMessage(error)}</Text>
      </Row>
    );
  }
  if (!status) {
    return (
      <Row>
        <Text color="fg.muted">Loading…</Text>
      </Row>
    );
  }
  if (!status.configured) {
    return (
      <Row>
        <Text color="fg.muted">
          {"This build of Fliets can't connect to intervals.icu: it was built without a client id."}
        </Text>
      </Row>
    );
  }
  if (status.connecting || connect.isPending) {
    return (
      <Row>
        <HStack gap={3}>
          <Spinner size="sm" />
          <Text>Allow Fliets in the browser window that opened…</Text>
        </HStack>
        <HStack>
          <Button size="sm" variant="ghost" onClick={() => cancel.mutate()}>
            Cancel
          </Button>
        </HStack>
      </Row>
    );
  }
  if (!status.account) {
    return (
      <Row>
        <Text color="fg.muted">
          Upload your rides to intervals.icu and keep your planned workouts in step with its
          calendar, both ways.
        </Text>
        <HStack>
          <Button size="sm" onClick={startConnecting}>
            Connect to intervals.icu
          </Button>
        </HStack>
      </Row>
    );
  }

  const { account } = status;
  const notRunnable = notRunnableText(status.notRunnable);
  return (
    <Row>
      <Stack gap={0.5}>
        <Text textStyle="sm" color="fg.muted">
          Connected as
        </Text>
        <Text>
          {account.athleteName ?? account.athleteId}
          {account.athleteName && (
            <Text as="span" color="fg.muted">
              {' '}
              ({account.athleteId})
            </Text>
          )}
        </Text>
      </Stack>
      {status.needsReconnect ? (
        <Text color="fg.error">
          {"intervals.icu no longer accepts Fliets's access. Connect again to go on syncing."}
        </Text>
      ) : (
        <HStack gap={2} color="fg.muted" textStyle="sm">
          {status.syncing && <Spinner size="xs" />}
          <Text>
            {status.syncing
              ? 'Syncing…'
              : status.lastSyncAt === null
                ? 'Not synced yet'
                : `Last synced ${formatDateTime(new Date(status.lastSyncAt), dateFormat)}`}
          </Text>
        </HStack>
      )}
      {status.error && !status.needsReconnect && (
        <Text textStyle="sm" color="fg.error">
          {status.error}
        </Text>
      )}
      {notRunnable && (
        <Text textStyle="sm" color="fg.muted">
          {notRunnable}
        </Text>
      )}
      <HStack gap={2} flexWrap="wrap">
        {status.needsReconnect ? (
          <Button size="sm" onClick={startConnecting}>
            Connect again
          </Button>
        ) : (
          <Button
            size="sm"
            variant="outline"
            disabled={status.syncing}
            onClick={() =>
              sync.mutate(undefined, { onError: (e) => showError('Could not sync', e) })
            }>
            <LuRefreshCw />
            Sync now
          </Button>
        )}
        <Button
          size="sm"
          variant="ghost"
          loading={disconnect.isPending}
          onClick={() =>
            disconnect.mutate(undefined, {
              onError: (e) => showError('Could not disconnect from intervals.icu', e),
            })
          }>
          Disconnect
        </Button>
      </HStack>
    </Row>
  );
};

const Row = ({ children }: { children: ReactNode }) => (
  <Stack gap={3} paddingX={4} paddingY={3}>
    {children}
  </Stack>
);
