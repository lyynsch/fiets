import { Box, Button, Flex, Heading } from '@chakra-ui/react';
import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useRef, useState } from 'react';
import { showError } from '@/errors';
import { useTauriEvent } from '@/useTauriEvent';
import { BluetoothDevice, DeviceKind } from './device.models';
import { DeviceList } from './DeviceList';

/** The command that connects a device as what discovery found it to be. */
const CONNECT_COMMAND: Record<DeviceKind, string> = {
  trainer: 'connect_to_device',
  heartRateMonitor: 'connect_to_heart_rate_monitor',
};

export const DevicePage = () => {
  const [devices, setDevices] = useState<BluetoothDevice[]>([]);
  const isScanning = useRef(false);
  const isConnecting = useRef(false);

  const startScanning = useCallback(() => {
    console.log('start scanning');
    if (isScanning.current) {
      return;
    }

    isScanning.current = true;
    invoke('start_fms_device_listener')
      .then(() => console.log('Started device listener'))
      .catch((e) => showError('Failed to start listening', e))
      .finally(() => (isScanning.current = false));
  }, []);

  const stopScanning = useCallback(() => {
    invoke('stop_fms_device_listener')
      .then(() => 'Stopped device listener')
      .catch((e) => showError('Failed to stop listening', e));
  }, []);

  const getDevices = useCallback(() => {
    invoke<BluetoothDevice[]>('get_fms_devices')
      .then((d) => {
        setDevices(d);
        console.log('devices', d);
      })
      .catch((e) => showError('Failed to get devices', e));
  }, []);

  const initFms = useCallback(() => {
    invoke('create_fms_for_connected_device')
      .then(() => {
        console.log('Initialized FMS state');
      })
      .catch((e) => {
        showError('Failed to set up the trainer', e);
      });
  }, []);

  const connectToDevice = useCallback((device: BluetoothDevice) => {
    if (isConnecting.current) {
      return;
    }

    isConnecting.current = true;
    invoke(CONNECT_COMMAND[device.kind], { deviceId: device.id })
      .catch((e) => showError('Failed to connect', e))
      .finally(() => (isConnecting.current = false));
  }, []);

  const disconnectTrainer = useCallback(() => {
    invoke('disconnect_from_device').catch((e) => showError('Failed to disconnect', e));
  }, []);

  const disconnectHeartRateMonitor = useCallback(() => {
    invoke('disconnect_from_heart_rate_monitor').catch((e) => showError('Failed to disconnect', e));
  }, []);

  useTauriEvent<BluetoothDevice[]>('fms_devices_updated', (updated) => {
    console.log(JSON.stringify(updated));
    setDevices(updated);
  });

  useEffect(() => {
    startScanning();
  }, [startScanning]);

  const ofKind = (kind: DeviceKind) => devices.filter((d) => d.kind === kind);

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
        <Button size="md" onClick={disconnectTrainer}>
          Disconnect trainer
        </Button>
        <Button size="md" onClick={disconnectHeartRateMonitor}>
          Disconnect heart rate monitor
        </Button>
        <Button size="md" onClick={initFms}>
          Init FMS context
        </Button>
      </Flex>
      <Heading size="md" marginBottom={2} marginTop={4}>
        Trainers
      </Heading>
      <DeviceList devices={ofKind('trainer')} onConnect={connectToDevice} />
      <Heading size="md" marginBottom={2} marginTop={4}>
        Heart rate monitors
      </Heading>
      <DeviceList devices={ofKind('heartRateMonitor')} onConnect={connectToDevice} />
    </Box>
  );
};
