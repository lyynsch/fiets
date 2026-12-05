import { Alert, Button, HStack, SimpleGrid, Spinner, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { useState } from 'react';
import { LuSearch } from 'react-icons/lu';
import { showError } from '@/errors';
import { Page } from '@/layout';
import {
  BluetoothDevice,
  BluetoothStatus,
  canScan,
  CONNECT_COMMAND,
  DeviceKind,
  devicesOfKind,
  DISCONNECT_COMMAND,
} from './device.models';
import { DeviceSection } from './DeviceSection';
import {
  ScanState,
  useBluetoothStatus,
  useDevices,
  useDevicesInUse,
  useDiscovery,
  useReconnectStatus,
} from './useDevices';

const KINDS: DeviceKind[] = ['trainer', 'heartRateMonitor'];

/**
 * Finds trainers and heart rate monitors while open, and connects one of each. The app connects
 * the last ones again at its next start.
 */
export const DevicePage = () => {
  const devices = useDevices();
  const inUse = useDevicesInUse();
  const reconnects = useReconnectStatus();
  const bluetoothStatus = useBluetoothStatus();
  const discovery = useDiscovery(canScan(bluetoothStatus));
  const [connecting, setConnecting] = useState<Partial<Record<DeviceKind, string>>>({});
  const [disconnecting, setDisconnecting] = useState<Partial<Record<DeviceKind, boolean>>>({});

  const connect = (device: BluetoothDevice) => {
    setConnecting((c) => ({ ...c, [device.kind]: device.id }));
    invoke(CONNECT_COMMAND[device.kind], { deviceId: device.id })
      .catch((e) => showError(`Could not connect to ${device.name}`, e))
      .finally(() => setConnecting((c) => ({ ...c, [device.kind]: undefined })));
  };

  const disconnect = (kind: DeviceKind) => {
    setDisconnecting((d) => ({ ...d, [kind]: true }));
    invoke(DISCONNECT_COMMAND[kind])
      .catch((e) => showError('Could not disconnect', e))
      .finally(() => setDisconnecting((d) => ({ ...d, [kind]: false })));
  };

  /** Also dismisses the note that it gave up. */
  const stopReconnecting = (kind: DeviceKind) => {
    invoke('stop_reconnecting', { kind }).catch((e) => showError('Could not stop looking', e));
  };

  return (
    <Page
      title="Devices"
      actions={
        canScan(bluetoothStatus) && (
          <ScanControl state={discovery.state} onStart={discovery.start} onStop={discovery.stop} />
        )
      }>
      {bluetoothStatus && <BluetoothAlert status={bluetoothStatus} />}
      <SimpleGrid columns={{ base: 1, lg: 2 }} gap={6} alignItems="start">
        {KINDS.map((kind) => (
          <DeviceSection
            key={kind}
            kind={kind}
            devices={devicesOfKind(devices, inUse[kind], reconnects[kind], kind)}
            gaveUp={!inUse[kind] && reconnects[kind]?.state === 'gaveUp'}
            scanState={discovery.state}
            canScan={canScan(bluetoothStatus)}
            connectingId={connecting[kind]}
            disconnecting={disconnecting[kind] ?? false}
            onConnect={connect}
            onDisconnect={disconnect}
            onStopReconnecting={stopReconnecting}
          />
        ))}
      </SimpleGrid>
    </Page>
  );
};

interface ScanControlProps {
  state: ScanState;
  onStart: () => void;
  onStop: () => void;
}

const ScanControl = ({ state, onStart, onStop }: ScanControlProps) =>
  state === 'stopped' ? (
    <Button variant="outline" onClick={onStart}>
      <LuSearch /> Search for devices
    </Button>
  ) : (
    <HStack gap={3}>
      <HStack gap={2} color="fg.muted" aria-live="polite">
        <Spinner size="sm" />
        <Text textStyle="sm">Searching…</Text>
      </HStack>
      <Button variant="outline" onClick={onStop}>
        Stop search
      </Button>
    </HStack>
  );

const STATUS_TEXT: Record<Exclude<BluetoothStatus, 'on' | 'unknown'>, [string, string]> = {
  off: [
    'Turn on Bluetooth first',
    'Bluetooth is off. Switch it on in the system settings so Fliets can find and connect your trainer and heart rate monitor.',
  ],
  unavailable: [
    'Bluetooth is not available',
    'No Bluetooth adapter was found. Fliets keeps checking for one.',
  ],
  unauthorized: [
    'Fliets may not use Bluetooth',
    'Allow Fliets to use Bluetooth in the system settings.',
  ],
};

/** Why devices can't be found or connected, while Bluetooth can't be used. */
const BluetoothAlert = ({ status }: { status: BluetoothStatus }) => {
  if (status === 'on' || status === 'unknown') {
    return null;
  }
  const [title, description] = STATUS_TEXT[status];
  return (
    <Alert.Root status="warning">
      <Alert.Indicator />
      <Alert.Content>
        <Alert.Title>{title}</Alert.Title>
        <Alert.Description>{description}</Alert.Description>
      </Alert.Content>
    </Alert.Root>
  );
};
