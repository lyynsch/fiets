import {
  Badge,
  Box,
  Button,
  HStack,
  IconButton,
  Input,
  Spinner,
  Stack,
  Table,
  Text,
} from '@chakra-ui/react';
import { open } from '@tauri-apps/plugin-dialog';
import { FormEvent, ReactNode, useState } from 'react';
import { LuPencil, LuRefreshCw, LuTrash2 } from 'react-icons/lu';
import { ConfirmDelete } from '@/components/ConfirmDelete';
import { errorMessage, showError } from '@/errors';
import { DateFormat, formatDateTime } from '@/profile/profile.models';
import { useDateFormat } from '@/profile/useUserProfile';
import {
  accountText,
  devicesText,
  ProfileChoice,
  profileDifferences,
  PROVIDER_LABELS,
  PROVIDERS,
  SyncDevice,
  SyncProvider,
} from './sync.models';
import {
  useCancelConnectSync,
  useConnectSync,
  useDisconnectSync,
  useKeepSyncProfile,
  useRemoveSyncDevice,
  useRenameSyncDevice,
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
          own cloud storage. Fiets keeps its files in a folder of its own there. Each ride shows on
          every device, with its chart and numbers on the one you rode it on.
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
      {status.profileChoice && <ProfileChoicePrompt choice={status.profileChoice} />}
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
          {status.paused && <Text>Paused while you ride: it goes on once the workout ends.</Text>}
          {status.lastSyncAt !== null && status.devices.every((device) => device.thisDevice) && (
            <Text>{devicesText(status.devices)}</Text>
          )}
        </Stack>
      )}
      {status.devices.length > 0 && (
        <Stack gap={2}>
          <Text textStyle="sm" color="fg.muted">
            Devices
          </Text>
          {status.devices.map((device) => (
            <DeviceRow key={device.id} device={device} dateFormat={dateFormat} />
          ))}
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

/** A device that syncs: its name (renamed in place) and, for another one, removing it */
const DeviceRow = ({ device, dateFormat }: { device: SyncDevice; dateFormat: DateFormat }) => {
  const rename = useRenameSyncDevice();
  const remove = useRemoveSyncDevice();
  const [draft, setDraft] = useState<string | null>(null);

  const save = (e: FormEvent) => {
    e.preventDefault();
    if (draft === null || draft.trim() === '' || draft.trim() === device.name) {
      setDraft(null);
      return;
    }
    rename.mutate(
      { id: device.id, name: draft.trim() },
      {
        onSuccess: () => setDraft(null),
        onError: (error) => showError('Could not rename the device', error),
      }
    );
  };

  if (draft !== null) {
    return (
      <form onSubmit={save}>
        <HStack gap={2}>
          <Input
            size="sm"
            autoFocus
            aria-label="Device name"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => e.key === 'Escape' && setDraft(null)}
          />
          <Button size="sm" type="submit" loading={rename.isPending}>
            Save
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>
            Cancel
          </Button>
        </HStack>
      </form>
    );
  }
  return (
    <HStack gap={2} justify="space-between">
      <Stack gap={0} minWidth={0}>
        <HStack gap={2}>
          <Text truncate>{device.name}</Text>
          {device.thisDevice && (
            <Badge size="sm" variant="subtle">
              This device
            </Badge>
          )}
        </HStack>
        {!device.thisDevice && (
          <Text textStyle="xs" color="fg.muted">
            {device.seenAt === null
              ? 'Nothing from it yet'
              : `Last change ${formatDateTime(new Date(device.seenAt), dateFormat)}`}
          </Text>
        )}
      </Stack>
      <HStack gap={0}>
        <IconButton
          size="sm"
          variant="ghost"
          aria-label={`Rename ${device.name}`}
          onClick={() => setDraft(device.name)}>
          <LuPencil />
        </IconButton>
        {!device.thisDevice && (
          <ConfirmDelete
            title={`Remove ${device.name}?`}
            description="It stops syncing and its files are deleted from the storage. Everything it synced stays here. To sync it again, turn syncing on there once more."
            confirmLabel="Remove"
            onConfirm={() =>
              remove.mutate(device.id, {
                onError: (error) => showError('Could not remove the device', error),
              })
            }>
            <IconButton
              size="sm"
              variant="ghost"
              colorPalette="red"
              aria-label={`Remove ${device.name}`}
              loading={remove.isPending}>
              <LuTrash2 />
            </IconButton>
          </ConfirmDelete>
        )}
      </HStack>
    </HStack>
  );
};

/** After connecting, when this device's profile and the synced one differ: which stays */
const ProfileChoicePrompt = ({ choice }: { choice: ProfileChoice }) => {
  const keep = useKeepSyncProfile();
  const differences = profileDifferences(choice);
  const pick = (thisDevice: boolean) =>
    keep.mutate(thisDevice, { onError: (e) => showError('Could not keep the profile', e) });

  return (
    <Box borderWidth="1px" borderColor="border.warning" borderRadius="md" padding={3}>
      <Stack gap={3}>
        <Text fontWeight="medium">Which profile should stay?</Text>
        <Text textStyle="sm" color="fg.muted">
          Your profile on this device differs from the one your other devices synced. Fiets shows
          the synced one until you pick.
        </Text>
        <Table.Root size="sm" variant="outline">
          <Table.Header>
            <Table.Row>
              <Table.ColumnHeader />
              <Table.ColumnHeader>This device had</Table.ColumnHeader>
              <Table.ColumnHeader>Synced</Table.ColumnHeader>
            </Table.Row>
          </Table.Header>
          <Table.Body>
            {differences.map((field) => (
              <Table.Row key={field.label}>
                <Table.Cell color="fg.muted">{field.label}</Table.Cell>
                <Table.Cell>{field.thisDevice}</Table.Cell>
                <Table.Cell>{field.synced}</Table.Cell>
              </Table.Row>
            ))}
          </Table.Body>
        </Table.Root>
        <HStack gap={2} flexWrap="wrap">
          <Button
            size="sm"
            variant="outline"
            loading={keep.isPending && keep.variables}
            disabled={keep.isPending}
            onClick={() => pick(true)}>
            {"Keep this device's"}
          </Button>
          <Button
            size="sm"
            loading={keep.isPending && !keep.variables}
            disabled={keep.isPending}
            onClick={() => pick(false)}>
            Keep the synced one
          </Button>
        </HStack>
      </Stack>
    </Box>
  );
};

const Row = ({ children }: { children: ReactNode }) => (
  <Stack gap={3} paddingX={4} paddingY={3}>
    {children}
  </Stack>
);
