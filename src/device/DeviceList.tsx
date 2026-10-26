import { Badge, Flex, Text } from '@chakra-ui/react';
import { BluetoothDevice } from './device.models';

interface DeviceListProps {
  devices: BluetoothDevice[];
  onConnect: (device: BluetoothDevice) => void;
}

/**
 * Discovered devices, each marked while it is connected. Clicking one connects it.
 */
export const DeviceList = ({ devices, onConnect }: DeviceListProps) => {
  if (devices.length === 0) {
    return <Text>No devices found</Text>;
  }

  // The id, not the address: some platforms (macOS) report the same placeholder for every device.
  return (
    <Flex direction="column">
      {devices.map((device) => (
        <Flex key={device.id} columnGap={2} alignItems="center">
          <Text cursor={'pointer'} onClick={() => onConnect(device)}>
            {device.name}
          </Text>
          {device.isConnected && <Badge colorPalette="green">Connected</Badge>}
        </Flex>
      ))}
    </Flex>
  );
};
