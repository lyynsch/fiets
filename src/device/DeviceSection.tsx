import {
  Alert,
  Badge,
  CloseButton,
  Button,
  Card,
  EmptyState,
  Flex,
  HStack,
  Icon,
  Spinner,
  Stack,
  Text,
} from '@chakra-ui/react';
import { IconType } from 'react-icons';
import { LuBike, LuHeartPulse } from 'react-icons/lu';
import { HeartRateData, RideData } from '@/ride/rideData.models';
import { useLatestEvent } from '@/useTauriEvent';
import { BluetoothDevice, DeviceKind, ListedDevice, NO_ADDRESS } from './device.models';
import { ScanState } from './useDevices';

interface KindText {
  title: string;
  description: string;
  icon: IconType;
  /** Shown while searching finds none */
  wakeHint: string;
  plural: string;
}

const KIND_TEXT: Record<DeviceKind, KindText> = {
  trainer: {
    title: 'Trainer',
    description: 'Sets the resistance and sends your power, cadence and speed',
    icon: LuBike,
    wakeHint: 'Pedal for a few seconds to wake your trainer.',
    plural: 'trainers',
  },
  heartRateMonitor: {
    title: 'Heart rate monitor',
    description: 'Sends your heart rate, recorded beside the ride',
    icon: LuHeartPulse,
    wakeHint: 'Put on your heart rate strap to wake it.',
    plural: 'heart rate monitors',
  },
};

interface DeviceSectionProps {
  kind: DeviceKind;
  /** The devices of `kind`, the one in use first (`devicesOfKind`) */
  devices: ListedDevice[];
  scanState: ScanState;
  /** Whether Bluetooth may be on, so the user can search and connect */
  canScan: boolean;
  /** The device of `kind` being connected, if any */
  connectingId: string | undefined;
  disconnecting: boolean;
  onConnect: (device: BluetoothDevice) => void;
  onDisconnect: (kind: DeviceKind) => void;
  /** The last run's device of `kind` wasn't found at startup, and none is in use */
  gaveUp: boolean;
  /** Stops looking for the last run's device, or dismisses that it wasn't found */
  onStopReconnecting: (kind: DeviceKind) => void;
}

/**
 * The trainers or the heart rate monitors found, with the one in use. Connecting another
 * replaces it.
 */
export const DeviceSection = ({
  kind,
  devices,
  scanState,
  canScan,
  connectingId,
  disconnecting,
  onConnect,
  onDisconnect,
  gaveUp,
  onStopReconnecting,
}: DeviceSectionProps) => {
  const text = KIND_TEXT[kind];

  return (
    <Card.Root variant="outline">
      <Card.Header>
        <HStack gap={3}>
          <Icon as={text.icon} boxSize={5} color="fg.muted" />
          <Card.Title>{text.title}</Card.Title>
        </HStack>
        <Card.Description>{text.description}</Card.Description>
      </Card.Header>
      <Card.Body gap={4}>
        {gaveUp && (
          <NotFound
            kindName={text.title.toLowerCase()}
            onDismiss={() => onStopReconnecting(kind)}
          />
        )}
        {devices.length === 0 ? (
          <NoDevices text={text} scanState={scanState} canScan={canScan} />
        ) : (
          <Stack as="ul" gap={2} listStyleType="none" aria-label={text.plural}>
            {/* The id, not the address: some platforms report the same one for every device. */}
            {devices.map(({ device, state }) => (
              <DeviceRow
                key={device.id}
                device={device}
                state={state}
                connecting={connectingId === device.id}
                busy={connectingId !== undefined || disconnecting}
                canConnect={canScan}
                disconnecting={disconnecting}
                onConnect={() => onConnect(device)}
                onDisconnect={() => onDisconnect(kind)}
                onStopReconnecting={() => onStopReconnecting(kind)}
              />
            ))}
          </Stack>
        )}
      </Card.Body>
    </Card.Root>
  );
};

/** The last run's device wasn't found at startup. */
const NotFound = ({ kindName, onDismiss }: { kindName: string; onDismiss: () => void }) => (
  <Alert.Root status="info" size="sm">
    <Alert.Indicator />
    <Alert.Content>
      <Alert.Title>Your {kindName} from last time wasn&rsquo;t found</Alert.Title>
      <Alert.Description>Switch it on, then connect it below.</Alert.Description>
    </Alert.Content>
    <CloseButton size="2xs" aria-label="Dismiss" onClick={onDismiss} />
  </Alert.Root>
);

interface NoDevicesProps {
  text: KindText;
  scanState: ScanState;
  canScan: boolean;
}

const NoDevices = ({ text, scanState, canScan }: NoDevicesProps) => {
  const searching = scanState !== 'stopped';
  const kindName = text.title.toLowerCase();
  const hint = searching
    ? text.wakeHint
    : canScan
      ? `Search for devices to find your ${kindName}.`
      : `Your ${kindName} shows up here once Bluetooth is on.`;
  return (
    <EmptyState.Root size="sm">
      <EmptyState.Content>
        <EmptyState.Indicator>
          {searching ? <Spinner size="md" /> : <Icon as={text.icon} />}
        </EmptyState.Indicator>
        <EmptyState.Title>
          {searching
            ? `Searching for ${text.plural}…`
            : canScan
              ? `No ${text.plural} found`
              : 'Waiting for Bluetooth'}
        </EmptyState.Title>
        <EmptyState.Description>{hint}</EmptyState.Description>
      </EmptyState.Content>
    </EmptyState.Root>
  );
};

interface DeviceRowProps {
  device: BluetoothDevice;
  state: ListedDevice['state'];
  connecting: boolean;
  /** A device of this kind is being connected or disconnected */
  busy: boolean;
  /** Bluetooth may be on; a device found earlier can't be connected while it's off */
  canConnect: boolean;
  disconnecting: boolean;
  onConnect: () => void;
  onDisconnect: () => void;
  onStopReconnecting: () => void;
}

/** Each state's highlight; none for a device to connect */
const ROW_PALETTE: Record<ListedDevice['state'], string | undefined> = {
  connected: 'green',
  reconnecting: 'orange',
  searching: 'blue',
  available: undefined,
};

const DeviceRow = ({
  device,
  state,
  connecting,
  busy,
  canConnect,
  disconnecting,
  onConnect,
  onDisconnect,
  onStopReconnecting,
}: DeviceRowProps) => {
  const inUse = state === 'connected' || state === 'reconnecting';
  const palette = ROW_PALETTE[state];
  return (
    <Flex
      as="li"
      alignItems="center"
      justifyContent="space-between"
      gap={3}
      paddingX={3}
      paddingY={2}
      borderRadius="l2"
      borderWidth="1px"
      colorPalette={palette}
      borderColor={palette ? 'colorPalette.emphasized' : 'border.muted'}
      bg={palette ? 'colorPalette.subtle' : undefined}>
      <Stack gap={0} minWidth={0} flex="1">
        <Text fontWeight="medium" wordBreak="break-word">
          {device.name}
        </Text>
        {state === 'connected' && (
          <HStack gap={2} rowGap={1} wrap="wrap">
            <Badge variant="solid" size="sm">
              Connected
            </Badge>
            <LiveReading kind={device.kind} />
          </HStack>
        )}
        {state === 'reconnecting' && (
          <HStack gap={2} rowGap={1} wrap="wrap">
            <Badge variant="solid" size="sm">
              Reconnecting
            </Badge>
            <Text textStyle="sm" color="fg.muted">
              The connection dropped
            </Text>
          </HStack>
        )}
        {state === 'searching' && (
          <HStack gap={2} rowGap={1} wrap="wrap">
            <Badge variant="solid" size="sm">
              <Spinner size="xs" /> Looking for it
            </Badge>
            <Text textStyle="sm" color="fg.muted">
              Connects as soon as it&rsquo;s found
            </Text>
          </HStack>
        )}
        {state === 'available' && device.address !== NO_ADDRESS && (
          <Text textStyle="xs" color="fg.muted" fontFamily="mono">
            {device.address}
          </Text>
        )}
      </Stack>
      {state === 'searching' ? (
        <Button
          size="sm"
          variant="outline"
          colorPalette="gray"
          flexShrink={0}
          onClick={onStopReconnecting}>
          Stop looking
        </Button>
      ) : inUse ? (
        <Button
          size="sm"
          variant="outline"
          colorPalette="gray"
          flexShrink={0}
          loading={disconnecting}
          disabled={busy && !disconnecting}
          onClick={onDisconnect}>
          Disconnect
        </Button>
      ) : (
        <Button
          size="sm"
          variant="subtle"
          flexShrink={0}
          loading={connecting}
          loadingText="Connecting"
          disabled={!canConnect || (busy && !connecting)}
          onClick={onConnect}>
          Connect
        </Button>
      )}
    </Flex>
  );
};

/** The connected device's latest values, so the user sees it works. */
const LiveReading = ({ kind }: { kind: DeviceKind }) =>
  kind === 'trainer' ? <TrainerReading /> : <HeartRateReading />;

const TrainerReading = () => {
  const data = useLatestEvent<RideData>('indoor_bike_data');
  const power = data?.power ?? '–';
  const cadence = data?.cadence != null ? Math.round(data.cadence) : '–';
  return (
    <Text textStyle="sm" color="fg.muted" whiteSpace="nowrap">
      {power} W · {cadence} rpm
    </Text>
  );
};

const HeartRateReading = () => {
  const data = useLatestEvent<HeartRateData>('heart_rate');
  return (
    <Text textStyle="sm" color="fg.muted" whiteSpace="nowrap">
      {data?.heartRate ?? '–'} bpm
    </Text>
  );
};
