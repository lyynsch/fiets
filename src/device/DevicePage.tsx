import { Box, Button, Flex, Heading, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api';
import { useCallback, useEffect, useState } from 'react';

interface BluetoothDevice {
  name: string;
  isConnected: boolean;
}

export const DevicePage = () => {
  const [devices, setDevices] = useState<BluetoothDevice[]>([]);

  const getDevices = useCallback(() => {
    invoke('list_fms_devices').then((d: unknown) => {
      setDevices(d as BluetoothDevice[]);
      console.log('devices', d);
    });
  }, []);

  useEffect(() => {
    getDevices();
  }, []);

  return (
    <Box>
      <Heading size="lg" marginBottom={2}>
        Devices
      </Heading>
      <Button size="md" onClick={getDevices}>
        Fetch 'em
      </Button>
      <Heading size="md" marginBottom={2} marginTop={4}>
        Compatible devices
      </Heading>
      <Flex direction="column">
        {devices.length > 0 ? devices.map((d) => <Text>{d.name}</Text>) : 'No devices found'}
      </Flex>
    </Box>
  );
};
