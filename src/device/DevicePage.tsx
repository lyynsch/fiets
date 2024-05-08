import { Box, Button, Flex, Heading, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api';
import { useCallback, useEffect, useState } from 'react';

interface BluetoothDevice {
  name: string;
  isConnected: boolean;
}

export const DevicePage = () => {
  const [devices, setDevices] = useState<BluetoothDevice[]>([]);
  const [connectedDevice, setConnectedDevice] = useState<string | undefined>();

  const getDevices = useCallback(() => {
    invoke('list_fms_devices').then((d: unknown) => {
      setDevices(d as BluetoothDevice[]);
      console.log('devices', d);
    });
  }, []);

  const initFms = useCallback(() => {
    invoke('init_fms')
    .then(() => console.log("Init fms successful"))
    .catch(() => console.log("Failed init fms"));
  }, []);


  const connectToDevice = useCallback((name: string) => {
    invoke('connect_to_device', { name })
      .then(() => setConnectedDevice(name))
      .catch((message) => console.error(message));
  }, []);

  useEffect(() => {
    getDevices();
  }, []);

  const deviceList = devices?.map((d) => (
    <Flex>
      <Text>{d.name}</Text>
    </Flex>
  ));

  return (
    <Box>
      <Heading size="lg" marginBottom={2}>
        Devices
      </Heading>
      <Flex columnGap={4}>
        <Button size="md" onClick={initFms}>
          Init FMS
        </Button>
        <Button size="md" onClick={getDevices}>
          Fetch 'em
        </Button>
      </Flex>
      <Heading size="md" marginBottom={2} marginTop={4}>
        Compatible devices
      </Heading>
      <Flex direction="column">
        {deviceList ?? 'No devices found'}
      </Flex>
    </Box>
  );
};
