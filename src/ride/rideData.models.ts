/** `RideData` in src-tauri/src/ride/ride_data.rs. Null: the trainer didn't send the value. */
export interface RideData {
  /** km/h */
  speed: number | null;
  /** W */
  power: number | null;
  /** rpm */
  cadence: number | null;
  resistance: number | null;
  /** m, the trainer's total */
  distance: number | null;
  /** ms since the Unix epoch, when the record was received */
  timestamp: number;
}

/** `HeartRateData` in src-tauri/src/ride/ride_data.rs */
export interface HeartRateData {
  /** bpm, null while the monitor has no skin contact */
  heartRate: number | null;
  /** ms since the Unix epoch, when the measurement was received */
  timestamp: number;
}
