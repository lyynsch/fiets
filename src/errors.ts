import { toaster } from '@/components/ui/toaster';

/** `AppError::kind()` in src-tauri/src/app/error.rs. Keep in sync. */
export type AppErrorKind =
  | 'bluetoothUnavailable'
  | 'bluetoothOff'
  | 'noTrainer'
  | 'unsupportedDevice'
  | 'deviceInUse'
  | 'shuttingDown'
  | 'bluetooth'
  | 'connection'
  | 'subscription'
  | 'controlPoint'
  | 'rideController'
  | 'workoutFile'
  | 'builtInWorkout'
  | 'workout'
  | 'storage'
  | 'intervals'
  | 'anotherAthlete'
  | 'sync'
  | 'export';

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

/** Logs a rejected `invoke` and shows it to the user as an error toast titled `title`. */
export const showError = (title: string, error: unknown): void => {
  console.error(`${title}. ${errorMessage(error)}`);
  toaster.create({ type: 'error', title, description: errorMessage(error) });
};
