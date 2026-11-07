/** `DeviceKindDto` in src-tauri/src/ipc/device.rs */
export type DeviceKind = 'trainer' | 'heartRateMonitor';

/** `BluetoothDevice` in src-tauri/src/ipc/device.rs */
export interface BluetoothDevice {
  /**
   * Unique on every platform. `connect_to_device` (a trainer) and `connect_to_heart_rate_monitor`
   * take it as `deviceId`.
   */
  id: string;
  name: string;
  kind: DeviceKind;
  isConnected: boolean;
  /** Not unique: some platforms (macOS) report `NO_ADDRESS` for every device. */
  address: string;
}

/**
 * `DevicesInUse` in src-tauri/src/ipc/device.rs: the trainer and the heart rate monitor Velo
 * uses, null without one. `isConnected` is false while Velo reconnects it.
 */
export interface DevicesInUse {
  trainer: BluetoothDevice | null;
  heartRateMonitor: BluetoothDevice | null;
}

/** Connected; in use, but its link is down and Velo reconnects it; or one to connect. */
export type DeviceState = 'connected' | 'reconnecting' | 'available';

export interface ListedDevice {
  device: BluetoothDevice;
  state: DeviceState;
}

/** `BluetoothStatusDto` in src-tauri/src/ipc/device.rs */
export type BluetoothStatus = 'on' | 'off' | 'unknown' | 'unavailable' | 'unauthorized';

/** What a platform that hides the addresses reports instead. */
export const NO_ADDRESS = '00:00:00:00:00:00';

/** The command that connects a device as what discovery found it to be. */
export const CONNECT_COMMAND: Record<DeviceKind, string> = {
  trainer: 'connect_to_device',
  heartRateMonitor: 'connect_to_heart_rate_monitor',
};

/** The command that disconnects the device of a kind. Each does nothing without one. */
export const DISCONNECT_COMMAND: Record<DeviceKind, string> = {
  trainer: 'disconnect_from_device',
  heartRateMonitor: 'disconnect_from_heart_rate_monitor',
};

/**
 * The devices of `kind`: the one in use first (discovery may not list it, as a connected device
 * stops advertising), then the others discovery found, in the order it found them. The device in
 * use says whether it is connected; discovery's flag can be a moment behind.
 */
export const devicesOfKind = (
  discovered: BluetoothDevice[],
  inUse: BluetoothDevice | null,
  kind: DeviceKind
): ListedDevice[] => {
  const others: ListedDevice[] = discovered
    .filter((d) => d.kind === kind && d.id !== inUse?.id)
    .map((device) => ({ device, state: 'available' }));
  if (!inUse) {
    return others;
  }
  return [{ device: inUse, state: inUse.isConnected ? 'connected' : 'reconnecting' }, ...others];
};

/** Whether discovery can be started: an unknown status may still turn out to be on. */
export const canScan = (status: BluetoothStatus | undefined): boolean =>
  status === 'on' || status === 'unknown';
