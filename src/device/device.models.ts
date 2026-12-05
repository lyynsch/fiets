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
 * `DevicesInUse` in src-tauri/src/ipc/device.rs: the trainer and the heart rate monitor Fliets
 * uses, null without one. `isConnected` is false while Fliets reconnects it.
 */
export interface DevicesInUse {
  trainer: BluetoothDevice | null;
  heartRateMonitor: BluetoothDevice | null;
}

/** `ReconnectStateDto` in src-tauri/src/ipc/device.rs */
export type ReconnectState = 'searching' | 'gaveUp';

/** `ReconnectDto`: the last run's device of a kind, which Fliets connects again at startup */
export interface Reconnect {
  /** A `BluetoothDevice` id */
  deviceId: string;
  state: ReconnectState;
}

/**
 * `ReconnectStatusDto` (`get_reconnect_status`, `reconnect_status`): the reconnect at startup
 * per kind, null without one, once it connected, or once the rider stopped it.
 */
export interface ReconnectStatus {
  trainer: Reconnect | null;
  heartRateMonitor: Reconnect | null;
}

/**
 * Connected; in use, but its link is down and Fliets reconnects it; the last run's device, which
 * Fliets looks for at startup; or one to connect.
 */
export type DeviceState = 'connected' | 'reconnecting' | 'searching' | 'available';

export interface ListedDevice {
  device: BluetoothDevice;
  state: DeviceState;
}

/** `BluetoothStatusDto` in src-tauri/src/ipc/device.rs */
export type BluetoothStatus = 'on' | 'off' | 'unknown' | 'unavailable' | 'unauthorized';

/** A kind in a sentence */
export const KIND_NAME: Record<DeviceKind, string> = {
  trainer: 'trainer',
  heartRateMonitor: 'heart rate monitor',
};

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
 * stops advertising), or else the last run's one Fliets is looking for, then the others discovery
 * found, in the order it found them. The device in use says whether it is connected; discovery's
 * flag can be a moment behind. The one looked for has its name once discovery found it.
 */
export const devicesOfKind = (
  discovered: BluetoothDevice[],
  inUse: BluetoothDevice | null,
  reconnect: Reconnect | null,
  kind: DeviceKind
): ListedDevice[] => {
  const first = firstDevice(discovered, inUse, reconnect, kind);
  const others: ListedDevice[] = discovered
    .filter((d) => d.kind === kind && d.id !== first?.device.id)
    .map((device) => ({ device, state: 'available' }));
  return first ? [first, ...others] : others;
};

const firstDevice = (
  discovered: BluetoothDevice[],
  inUse: BluetoothDevice | null,
  reconnect: Reconnect | null,
  kind: DeviceKind
): ListedDevice | null => {
  if (inUse) {
    return { device: inUse, state: inUse.isConnected ? 'connected' : 'reconnecting' };
  }
  if (reconnect?.state !== 'searching') {
    return null;
  }
  const found = discovered.find((d) => d.id === reconnect.deviceId);
  const device = found ?? {
    id: reconnect.deviceId,
    name: `Your ${KIND_NAME[kind]} from last time`,
    kind,
    isConnected: false,
    address: NO_ADDRESS,
  };
  return { device, state: 'searching' };
};

/** Whether discovery can be started: an unknown status may still turn out to be on. */
export const canScan = (status: BluetoothStatus | undefined): boolean =>
  status === 'on' || status === 'unknown';
