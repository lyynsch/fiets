import { Box, Button, Flex, Heading, Text } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { listen, Event } from '@tauri-apps/api/event';
import { useCallback, useEffect, useRef, useState } from 'react';
import { errorMessage } from '@/errors';

/** `BluetoothDevice` in src-tauri/src/bluetooth/dto.rs */
interface BluetoothDevice {
  name: string;
  isConnected: boolean;
  address: string;
}

export const DevicePage = () => {
  const [devices, setDevices] = useState<BluetoothDevice[]>([]);
  const isScanning = useRef(false);
  const [_, setConnectedDevice] = useState<string | undefined>();
  const isConnecting = useRef(false);

  const startScanning = useCallback(() => {
    console.log('start scanning');
    if (isScanning.current) {
      return;
    }

    isScanning.current = true;
    invoke('start_fms_device_listener')
      .then(() => console.log('Started device listener'))
      .catch((e) => console.error(`Failed to start listening. ${errorMessage(e)}`))
      .finally(() => (isScanning.current = false));
  }, []);

  const stopScanning = useCallback(() => {
    invoke('stop_fms_device_listener')
      .then(() => 'Stopped device listener')
      .catch((e) => console.error(`Failed to stop listening. ${errorMessage(e)}`));
  }, []);

  const getDevices = useCallback(() => {
    invoke('get_fms_devices')
      .then((d: unknown) => {
        setDevices(d as BluetoothDevice[]);
        console.log('devices', d);
      })
      .catch((e) => console.error(`Failed to get devices. ${errorMessage(e)}`));
  }, []);

  const initFms = useCallback(() => {
    invoke('create_fms_for_connected_device')
      .then(() => {
        console.log('Initialized FMS state');
      })
      .catch((e) => {
        console.error(`Failed to init fms. ${errorMessage(e)}`);
      });
  }, []);

  const connectToDevice = useCallback((name: string) => {
    if (isConnecting.current) {
      return;
    }

    isConnecting.current = true;
    invoke('connect_to_device', { name })
      .then(() => setConnectedDevice(name))
      .catch((e) => console.error(`Failed to connect. ${errorMessage(e)}`))
      .finally(() => (isConnecting.current = false));
  }, []);

  useEffect(() => {
    const unlisten = listen('fms_devices_updated', (event: Event<BluetoothDevice[]>) => {
      console.log(JSON.stringify(event));
      setDevices(event.payload);
    });
    startScanning();
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Not the address alone: some platforms (macOS) report the same placeholder for every device.
  const deviceList = devices?.map((d) => (
    <Flex key={`${d.address}-${d.name}`}>
      <Text cursor={'pointer'} onClick={() => connectToDevice(d.name)}>
        {d.name}
      </Text>
    </Flex>
  ));

  return (
    <Box>
      <Heading size="lg" marginBottom={2}>
        Devices
      </Heading>
      <Flex columnGap={4}>
        <Button size="md" onClick={() => startScanning()}>
          Start scanning
        </Button>
        <Button size="md" onClick={stopScanning}>
          Stop scanning
        </Button>
        <Button size="md" onClick={getDevices}>
          Get device list
        </Button>
        <Button size="md" onClick={initFms}>
          Init FMS context
        </Button>
      </Flex>
      <Heading size="md" marginBottom={2} marginTop={4}>
        Compatible devices
      </Heading>
      <Flex direction="column">{deviceList ?? 'No devices found'}</Flex>
    </Box>
  );
};
