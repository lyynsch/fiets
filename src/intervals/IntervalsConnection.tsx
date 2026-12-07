import {
  Button,
  CloseButton,
  Dialog,
  HStack,
  Portal,
  Spinner,
  Stack,
  Text,
} from '@chakra-ui/react';
import { ReactNode, useState } from 'react';
import { LuRefreshCw } from 'react-icons/lu';
import { errorMessage, isAppError, showError } from '@/errors';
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
  /** Why connecting the athlete signed in as was refused, until the rider answers */
  const [anotherAthlete, setAnotherAthlete] = useState<string | null>(null);

  const startConnecting = (replace = false) =>
    connect.mutate(
      { replace },
      {
        onError: (e) => {
          if (isAppError(e) && e.kind === 'anotherAthlete') {
            setAnotherAthlete(e.message);
          } else {
            showError('Fiets was not connected to intervals.icu', e);
          }
        },
      }
    );
  const anotherAthleteDialog = (
    <AnotherAthleteDialog
      message={anotherAthlete}
      onClose={() => setAnotherAthlete(null)}
      onConnect={() => {
        setAnotherAthlete(null);
        startConnecting(true);
      }}
    />
  );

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
          {"This build of Fiets can't connect to intervals.icu: it was built without a client id."}
        </Text>
      </Row>
    );
  }
  if (status.connecting || connect.isPending) {
    return (
      <Row>
        <HStack gap={3}>
          <Spinner size="sm" />
          <Text>Allow Fiets in the browser window that opened…</Text>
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
        {status.linkedAthlete && (
          <Text textStyle="sm" color="fg.muted">
            {`Your plans are linked to ${status.linkedAthlete}'s account. Connect it on this device too to sync from here.`}
          </Text>
        )}
        {status.error && (
          <Text textStyle="sm" color="fg.error">
            {status.error}
          </Text>
        )}
        <HStack>
          <Button size="sm" onClick={() => startConnecting()}>
            Connect to intervals.icu
          </Button>
        </HStack>
        {anotherAthleteDialog}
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
          {"intervals.icu no longer accepts Fiets's access. Connect again to go on syncing."}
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
          <Button size="sm" onClick={() => startConnecting()}>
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
      {anotherAthleteDialog}
    </Row>
  );
};

interface AnotherAthleteDialogProps {
  /** Open while set: whose account the plans are linked to and who signed in */
  message: string | null;
  onClose: () => void;
  onConnect: () => void;
}

/** Asks before connecting another athlete than the plans are linked to */
const AnotherAthleteDialog = ({ message, onClose, onConnect }: AnotherAthleteDialogProps) => (
  <Dialog.Root
    role="alertdialog"
    size="sm"
    open={message !== null}
    onOpenChange={(e) => !e.open && onClose()}>
    <Portal>
      <Dialog.Backdrop />
      <Dialog.Positioner>
        <Dialog.Content>
          <Dialog.Header>
            <Dialog.Title>Connect another athlete?</Dialog.Title>
          </Dialog.Header>
          <Dialog.Body>
            <Stack gap={2}>
              <Text>{message}</Text>
              <Text color="fg.muted">
                Your plans stay in Fiets, but are no longer linked to that account&apos;s calendar,
                on every device that syncs. You sign in once more to connect.
              </Text>
            </Stack>
          </Dialog.Body>
          <Dialog.Footer>
            <Dialog.ActionTrigger asChild>
              <Button variant="outline">Cancel</Button>
            </Dialog.ActionTrigger>
            <Button colorPalette="red" onClick={onConnect}>
              Connect anyway
            </Button>
          </Dialog.Footer>
          <Dialog.CloseTrigger asChild>
            <CloseButton size="sm" />
          </Dialog.CloseTrigger>
        </Dialog.Content>
      </Dialog.Positioner>
    </Portal>
  </Dialog.Root>
);

const Row = ({ children }: { children: ReactNode }) => (
  <Stack gap={3} paddingX={4} paddingY={3}>
    {children}
  </Stack>
);
