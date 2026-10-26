/** `BluetoothDevice` in src-tauri/src/bluetooth/dto.rs */
export interface BluetoothDevice {
  /** Unique on every platform. `connect_to_device` takes it as `deviceId`. */
  id: string;
  name: string;
  isConnected: boolean;
  address: string;
}
