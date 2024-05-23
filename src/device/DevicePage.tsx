import { Box, Button, Flex, Heading, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api';
import { listen, Event } from '@tauri-apps/api/event';
import { useCallback, useEffect, useState } from 'react';

interface BluetoothDevice {
  name: string;
  isConnected: boolean;
}

export const DevicePage = () => {
  const [devices, setDevices] = useState<BluetoothDevice[]>([]);
  // const [connectedDevice, setConnectedDevice] = useState<string | undefined>();

  const startScanning = useCallback(() => {
    console.log('start scanning');
    invoke('start_fms_device_listener')
      .then(() => 'Started device listener')
      .catch(() => console.log('Failed start listening'));
  }, []);

  const stopScanning = useCallback(() => {
    invoke('stop_fms_device_listener')
      .then(() => 'Stopped device listener')
      .catch(() => console.log('Failed stop listening'));
  }, []);


  const getDevices = useCallback(() => {
    invoke('list_fms_devices').then((d: unknown) => {
      setDevices(d as BluetoothDevice[]);
      console.log('devices', d);
    });
  }, []);

  const initFms = useCallback(() => {
    invoke('init_fms')
    .then(() => console.log('Init fms successful'))
    .catch(() => console.log('Failed init fms'));
  }, []);

  // const connectToDevice = useCallback((name: string) => {
  //   invoke('connect_to_device', { name })
  //     .then(() => setConnectedDevice(name))
  //     .catch((message) => console.error(message));
  // }, []);

  useEffect(() => {
    listen('fms_devices_updated', (event: Event<BluetoothDevice[]>) => {
      console.log(JSON.stringify(event));
      setDevices(event.payload);
    });
    startScanning();
  }, []);


  const deviceList = devices?.map((d) => (
    <Flex>
      <Text>{d.name}</Text>
    </Flex>
  ));

  return (
    <Box>
      <Heading size='lg' marginBottom={2}>
        Devices
      </Heading>
      <Flex columnGap={4}>
        <Button size='md' onClick={startScanning}>
          Start scanning
        </Button>
        <Button size='md' onClick={stopScanning}>
          Stop scanning
        </Button>
        <Button size='md' onClick={initFms}>
          Init FMS
        </Button>
        <Button size='md' onClick={getDevices}>
          Fetch 'em
        </Button>
      </Flex>
      <Heading size='md' marginBottom={2} marginTop={4}>
        Compatible devices
      </Heading>
      <Flex direction='column'>
        {deviceList ?? 'No devices found'}
      </Flex>
    </Box>
  );
};
