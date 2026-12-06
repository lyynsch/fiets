import { Button, HStack, Spinner, Stack, Text } from '@chakra-ui/react';
import { open } from '@tauri-apps/plugin-dialog';
import { ReactNode } from 'react';
import { LuRefreshCw } from 'react-icons/lu';
import { errorMessage, showError } from '@/errors';
import { formatDateTime } from '@/profile/profile.models';
import { useDateFormat } from '@/profile/useUserProfile';
import { accountText, devicesText, PROVIDER_LABELS, PROVIDERS, SyncProvider } from './sync.models';
import {
  useCancelConnectSync,
  useConnectSync,
  useDisconnectSync,
  useSyncNow,
  useSyncStatus,
} from './useSync';

/**
 * Syncing with the rider's other devices, for the profile: off until the rider picks a
 * storage (signing in in the browser, or picking a folder), then where, the other devices, the
 * last sync, sync now and turning it off.
 */
export const SyncConnection = () => {
  const { data: status, error } = useSyncStatus();
  const dateFormat = useDateFormat();
  const connect = useConnectSync();
  const cancel = useCancelConnectSync();
  const disconnect = useDisconnectSync();
  const syncNow = useSyncNow();

  const startConnecting = async (provider: SyncProvider) => {
    let folder: string | undefined;
    if (provider === 'folder') {
      const picked = await open({ title: 'Sync through a folder', directory: true });
      if (picked === null) {
        return;
      }
      folder = picked;
    }
    connect.mutate(
      { provider, folder },
      { onError: (e) => showError('Syncing was not turned on', e) }
    );
  };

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
  if (status.connecting || (connect.isPending && connect.variables?.provider !== 'folder')) {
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
    const providers = PROVIDERS.filter((p) => status.available.includes(p));
    return (
      <Row>
        <Text color="fg.muted">
          Keep your workout library, plans and profile the same on all your devices, through your
          own cloud storage. Fiets keeps its files in a folder of its own there. Your rides stay on
          the device you rode them on, and go to intervals.icu if you connect it.
        </Text>
        {providers.length === 0 ? (
          <Text color="fg.muted">
            {"This build of Fiets can't sync: it was built without the storages' client ids."}
          </Text>
        ) : (
          <HStack gap={2} flexWrap="wrap">
            {providers.map((provider) => (
              <Button
                key={provider}
                size="sm"
                variant="outline"
                loading={connect.isPending && connect.variables?.provider === provider}
                onClick={() => void startConnecting(provider)}>
                {provider === 'folder' ? 'A folder…' : PROVIDER_LABELS[provider]}
              </Button>
            ))}
          </HStack>
        )}
        {status.available.includes('folder') && (
          <Text textStyle="sm" color="fg.muted">
            A folder works with iCloud Drive, Syncthing or any storage whose app keeps a folder in
            step on this computer.
          </Text>
        )}
      </Row>
    );
  }

  const { account } = status;
  return (
    <Row>
      <Stack gap={0.5}>
        <Text textStyle="sm" color="fg.muted">
          Syncing through
        </Text>
        <Text wordBreak="break-all">{accountText(account)}</Text>
      </Stack>
      {status.needsReconnect ? (
        <Text color="fg.error">
          {`${PROVIDER_LABELS[account.provider]} no longer accepts Fiets's access. Connect again to go on syncing.`}
        </Text>
      ) : (
        <Stack gap={1} color="fg.muted" textStyle="sm">
          <HStack gap={2}>
            {status.syncing && <Spinner size="xs" />}
            <Text>
              {status.syncing
                ? 'Syncing…'
                : status.lastSyncAt === null
                  ? 'Not synced yet'
                  : `Last synced ${formatDateTime(new Date(status.lastSyncAt), dateFormat)}`}
            </Text>
          </HStack>
          {status.lastSyncAt !== null && <Text>{devicesText(status.devices)}</Text>}
        </Stack>
      )}
      {status.error && !status.needsReconnect && (
        <Text textStyle="sm" color="fg.error">
          {status.error}
        </Text>
      )}
      {status.warning && (
        <Text textStyle="sm" color="fg.warning">
          {status.warning}
        </Text>
      )}
      <HStack gap={2} flexWrap="wrap">
        {status.needsReconnect ? (
          <Button size="sm" onClick={() => void startConnecting(account.provider)}>
            Connect again
          </Button>
        ) : (
          <Button
            size="sm"
            variant="outline"
            disabled={status.syncing}
            onClick={() =>
              syncNow.mutate(undefined, { onError: (e) => showError('Could not sync', e) })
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
              onError: (e) => showError('Could not turn syncing off', e),
            })
          }>
          Turn off
        </Button>
      </HStack>
      <Text textStyle="sm" color="fg.muted">
        Turning it off keeps everything on this device and stops sending its changes.
      </Text>
    </Row>
  );
};

const Row = ({ children }: { children: ReactNode }) => (
  <Stack gap={3} paddingX={4} paddingY={3}>
    {children}
  </Stack>
);
