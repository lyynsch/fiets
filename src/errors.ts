/** `AppError::kind()` in src-tauri/src/error.rs. Keep in sync. */
export type AppErrorKind =
  | 'bluetoothUnavailable'
  | 'notConnected'
  | 'noTrainer'
  | 'unsupportedDevice'
  | 'connection'
  | 'subscription'
  | 'controlPoint'
  | 'rideController'
  | 'rideDataProvider'
  | 'workoutParser'
  | 'workout';

/** What every backend command rejects with. */
export interface AppError {
  kind: AppErrorKind;
  message: string;
}

export const isAppError = (error: unknown): error is AppError =>
  typeof error === 'object' && error !== null && 'kind' in error && 'message' in error;

/** Readable message for a rejected `invoke`. Tauri itself can also reject with a plain string. */
export const errorMessage = (error: unknown): string =>
  isAppError(error) ? error.message : String(error);
