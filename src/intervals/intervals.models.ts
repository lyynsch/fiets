import { RideUpload } from '@/history/history.models';

/** `IntervalsStatusDto` in src-tauri/src/ipc/intervals.rs: the connection to intervals.icu */
export interface IntervalsStatus {
  /** Whether this build can connect at all */
  configured: boolean;
  /** The account Fiets is connected to, null if none */
  account: IntervalsAccount | null;
  /** Waiting for the rider to sign in in the browser */
  connecting: boolean;
  syncing: boolean;
  /** Unix ms, the last plan sync that went through */
  lastSyncAt: number | null;
  /** What went wrong last, until something goes through */
  error: string | null;
  /** intervals.icu no longer accepts Fiets's access: connect again */
  needsReconnect: boolean;
  /** Planned rides on intervals.icu that Fiets can't run */
  notRunnable: number;
  /**
   * While not connected here: the athlete the plans are linked to (connected on another device
   * that syncs, or here before), null if none
   */
  linkedAthlete: string | null;
  /** Changes whenever the plans or the rides' uploads changed */
  revision: number;
}

export interface IntervalsAccount {
  athleteId: string;
  athleteName: string | null;
}

/** The activity's page on intervals.icu */
export const activityUrl = (activityId: string): string =>
  `https://intervals.icu/activities/${encodeURIComponent(activityId)}`;

/** What the rider can do about a ride's upload, if anything */
export type UploadAction = 'upload' | 'retry' | null;

/**
 * Whether a ride can be uploaded now: one never queued (ridden before connecting), or one that
 * failed. Nothing while not connected, or while it is waiting or uploaded.
 */
export const uploadAction = (upload: RideUpload | null, connected: boolean): UploadAction => {
  if (!connected) {
    return null;
  }
  if (upload === null) {
    return 'upload';
  }
  return upload.status === 'failed' ? 'retry' : null;
};

/** The planned rides Fiets left on intervals.icu, as a sentence; null for none */
export const notRunnableText = (count: number): string | null => {
  if (count === 0) {
    return null;
  }
  const rides = count === 1 ? '1 planned ride' : `${count} planned rides`;
  return `${rides} on intervals.icu ${count === 1 ? 'has' : 'have'} no steps Fiets can ride. They stay there and aren't in Fiets's calendar.`;
};
