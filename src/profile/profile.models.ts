/** `UserProfile` in src-tauri/src/ipc/profile.rs */
export interface UserProfile {
  /** May be empty */
  name: string;
  weightKg: number | null;
  /** W */
  ftp: number | null;
}
