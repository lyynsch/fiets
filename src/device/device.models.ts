/** `DeviceKind` in src-tauri/src/bluetooth/dto.rs */
export type DeviceKind = 'trainer' | 'heartRateMonitor';

/** `BluetoothDevice` in src-tauri/src/bluetooth/dto.rs */
export interface BluetoothDevice {
  /**
   * Unique on every platform. `connect_to_device` (a trainer) and `connect_to_heart_rate_monitor`
   * take it as `deviceId`.
   */
  id: string;
  name: string;
  kind: DeviceKind;
  isConnected: boolean;
  address: string;
}
