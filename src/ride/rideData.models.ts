/** `RideData` in src-tauri/src/ride/ride_data.rs */
export interface RideData {
  /** km/h */
  speed: number;
  /** W */
  power: number;
  /** rpm */
  cadence: number;
  resistance: number;
  inclination: number;
  /** m */
  distance: number;
  /** ms since the Unix epoch, when the record was received */
  timestamp: number;
}
