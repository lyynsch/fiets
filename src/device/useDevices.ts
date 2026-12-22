import { useQuery, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { useEffect, useState } from 'react';
import { showError } from '@/errors';
import { useTauriEvent } from '@/useTauriEvent';
import { BluetoothDevice, BluetoothStatus, DevicesInUse, ReconnectStatus } from './device.models';

const DEVICES_KEY = ['devices'] as const;
const BLUETOOTH_STATUS_KEY = ['bluetoothStatus'] as const;
const DEVICES_IN_USE_KEY = ['devicesInUse'] as const;
const RECONNECT_STATUS_KEY = ['reconnectStatus'] as const;

const NO_DEVICES: BluetoothDevice[] = [];

/**
 * The discovered devices: the list the backend last sent (`get_discovered_devices`), loaded
 * once, then each `devices_updated` (DEVICES_UPDATED in src-tauri/src/app/events.rs). The
 * backend sends the list only when it changes, so a page loaded again (a reload) must ask for
 * it. `useFollowDevices` keeps it for the whole app, and the device page has it when it opens
 * again. None until loaded.
 */
export const useDevices = (): BluetoothDevice[] => {
  const query = useQuery({
    queryKey: DEVICES_KEY,
    queryFn: () => invoke<BluetoothDevice[]>('get_discovered_devices'),
    staleTime: Infinity,
    gcTime: Infinity,
  });
  useEffect(() => {
    if (query.isError) {
      showError('Could not get the devices found', query.error);
    }
  }, [query.isError, query.error]);
  return query.data ?? NO_DEVICES;
};

/**
 * Keeps `useDevices` up to date, and `useDevicesInUse`: DEVICES_UPDATED also comes when the
 * trainer or the heart rate monitor is replaced or its link goes up or down. Called once, in
 * `App`.
 */
export const useFollowDevices = () => {
  const queryClient = useQueryClient();
  useTauriEvent<BluetoothDevice[]>('devices_updated', (devices) => {
    // A load still under way may have read an older list: it mustn't overwrite this one.
    void queryClient.cancelQueries({ queryKey: DEVICES_KEY });
    queryClient.setQueryData<BluetoothDevice[]>(DEVICES_KEY, devices);
    void queryClient.invalidateQueries({ queryKey: DEVICES_IN_USE_KEY });
  });
};

const NO_DEVICES_IN_USE: DevicesInUse = { trainer: null, heartRateMonitor: null };

/**
 * The trainer and the heart rate monitor in use (`get_devices_in_use`), none until loaded.
 * Fetched again on every DEVICES_UPDATED (`useFollowDevices`).
 */
export const useDevicesInUse = (): DevicesInUse => {
  const query = useQuery({
    queryKey: DEVICES_IN_USE_KEY,
    queryFn: () => invoke<DevicesInUse>('get_devices_in_use'),
  });
  useEffect(() => {
    if (query.isError) {
      showError('Could not get the connected devices', query.error);
    }
  }, [query.isError, query.error]);
  return query.data ?? NO_DEVICES_IN_USE;
};

/**
 * Whether Bluetooth can be used (`get_bluetooth_status`), and each change of it while mounted
 * (`bluetooth_status`, BLUETOOTH_STATUS). Undefined until it is known.
 */
export const useBluetoothStatus = (): BluetoothStatus | undefined => {
  const queryClient = useQueryClient();
  useTauriEvent<BluetoothStatus>('bluetooth_status', (status) =>
    queryClient.setQueryData<BluetoothStatus>(BLUETOOTH_STATUS_KEY, status)
  );
  return useQuery({
    queryKey: BLUETOOTH_STATUS_KEY,
    queryFn: () => invoke<BluetoothStatus>('get_bluetooth_status'),
  }).data;
};

const NO_RECONNECTS: ReconnectStatus = { trainer: null, heartRateMonitor: null };

/**
 * The reconnect at startup of the last run's devices (`get_reconnect_status`), and each change
 * of it while mounted (`reconnect_status`, RECONNECT_STATUS). None until loaded.
 */
export const useReconnectStatus = (): ReconnectStatus => {
  const queryClient = useQueryClient();
  useTauriEvent<ReconnectStatus>('reconnect_status', (status) =>
    queryClient.setQueryData<ReconnectStatus>(RECONNECT_STATUS_KEY, status)
  );
  return (
    useQuery({
      queryKey: RECONNECT_STATUS_KEY,
      queryFn: () => invoke<ReconnectStatus>('get_reconnect_status'),
    }).data ?? NO_RECONNECTS
  );
};

export type ScanState = 'stopped' | 'starting' | 'scanning';

/**
 * Discovery while mounted (`start_device_discovery`, `stop_device_discovery`): it starts when
 * `canScan` and the user hasn't stopped it, and stops on unmount, when the user stops it or
 * `canScan` turns false. A failed start leaves it stopped until the user starts it again.
 * Discovery shares the adapter's scan with the reconnect at startup, so stopping it doesn't
 * stop that.
 */
export const useDiscovery = (canScan: boolean) => {
  const [wanted, setWanted] = useState(true);
  const [state, setState] = useState<ScanState>('stopped');

  useEffect(() => {
    if (!wanted || !canScan) {
      return;
    }
    let active = true;
    setState('starting');
    invoke('start_device_discovery')
      .then(() => active && setState('scanning'))
      .catch((e) => {
        if (active) {
          setState('stopped');
          setWanted(false);
          showError('Could not search for devices', e);
        }
      });
    return () => {
      active = false;
      setState('stopped');
      invoke('stop_device_discovery').catch((e) => showError('Could not stop the search', e));
    };
  }, [wanted, canScan]);

  return {
    state,
    start: () => setWanted(true),
    stop: () => setWanted(false),
  };
};
