/** `RideData` in src-tauri/src/ipc/ride.rs. Null: the trainer didn't send the value. */
export interface RideData {
  /** km/h */
  speed: number | null;
  /** W */
  power: number | null;
  /** rpm */
  cadence: number | null;
  /** m, the trainer's total */
  distance: number | null;
  /** ms since the Unix epoch, when the record was passed on */
  timestamp: number;
}

/** `HeartRateData` in src-tauri/src/ipc/ride.rs */
export interface HeartRateData {
  /** bpm, null while the monitor has no skin contact */
  heartRate: number | null;
  /** ms since the Unix epoch, when the measurement was passed on */
  timestamp: number;
}
