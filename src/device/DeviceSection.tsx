import {
  Badge,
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
  /** Whether Bluetooth may be on, so the user can search */
  canScan: boolean;
  /** The device of `kind` being connected, if any */
  connectingId: string | undefined;
  disconnecting: boolean;
  onConnect: (device: BluetoothDevice) => void;
  onDisconnect: (kind: DeviceKind) => void;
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
      <Card.Body>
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
                disconnecting={disconnecting}
                onConnect={() => onConnect(device)}
                onDisconnect={() => onDisconnect(kind)}
              />
            ))}
          </Stack>
        )}
      </Card.Body>
    </Card.Root>
  );
};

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
          {searching ? `Searching for ${text.plural}…` : `No ${text.plural} found`}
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
  disconnecting: boolean;
  onConnect: () => void;
  onDisconnect: () => void;
}

const DeviceRow = ({
  device,
  state,
  connecting,
  busy,
  disconnecting,
  onConnect,
  onDisconnect,
}: DeviceRowProps) => {
  const inUse = state !== 'available';
  const palette = state === 'connected' ? 'green' : 'orange';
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
      colorPalette={inUse ? palette : undefined}
      borderColor={inUse ? 'colorPalette.emphasized' : 'border.muted'}
      bg={inUse ? 'colorPalette.subtle' : undefined}>
      <Stack gap={0} minWidth={0}>
        <Text fontWeight="medium" wordBreak="break-word">
          {device.name}
        </Text>
        {state === 'connected' && (
          <HStack gap={2}>
            <Badge variant="solid" size="sm">
              Connected
            </Badge>
            <LiveReading kind={device.kind} />
          </HStack>
        )}
        {state === 'reconnecting' && (
          <HStack gap={2}>
            <Badge variant="solid" size="sm">
              Reconnecting
            </Badge>
            <Text textStyle="sm" color="fg.muted">
              The connection dropped
            </Text>
          </HStack>
        )}
        {!inUse && device.address !== NO_ADDRESS && (
          <Text textStyle="xs" color="fg.muted" fontFamily="mono">
            {device.address}
          </Text>
        )}
      </Stack>
      {inUse ? (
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
          disabled={busy && !connecting}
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
