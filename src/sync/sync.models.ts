import { formatWeight, type UserProfile } from '@/profile/profile.models';

/** `SyncProviderDto` in src-tauri/src/ipc/sync.rs: where the devices meet */
export type SyncProvider = 'googleDrive' | 'folder';

/** `SyncStatusDto` in src-tauri/src/ipc/sync.rs: syncing with the rider's other devices */
export interface SyncStatus {
  /** The providers this build can connect */
  available: SyncProvider[];
  /** The storage Fiets syncs through, null while syncing is off */
  account: SyncAccount | null;
  /** Waiting for the rider to sign in in the browser */
  connecting: boolean;
  syncing: boolean;
  /** Unix ms, the last round that went through */
  lastSyncAt: number | null;
  /** What went wrong last, until a round goes through */
  error: string | null;
  /** A problem that didn't stop syncing */
  warning: string | null;
  /** The storage no longer takes Fiets's access: connect again */
  needsReconnect: boolean;
  /** The devices that sync through the storage, this one first */
  devices: SyncDevice[];
  /**
   * Set after connecting when this device's profile and the synced one differ: the rider picks
   * which to keep
   */
  profileChoice: ProfileChoice | null;
  /** Rounds wait while a workout runs */
  paused: boolean;
  /** Changes whenever another device's changes were written here */
  revision: number;
}

/** `SyncDeviceDto`: a device that syncs through the storage */
export interface SyncDevice {
  /** Its site id */
  id: string;
  name: string;
  thisDevice: boolean;
  /** Unix ms, the newest of its files merged here, null for this device or none yet */
  seenAt: number | null;
}

/** `ProfileChoiceDto`: the profile this device had before syncing, and the one it got */
export interface ProfileChoice {
  thisDevice: UserProfile;
  synced: UserProfile;
}

export interface SyncAccount {
  provider: SyncProvider;
  accountName: string | null;
  folder: string | null;
}

export const PROVIDER_LABELS: Record<SyncProvider, string> = {
  googleDrive: 'Google Drive',
  folder: 'A folder',
};

/** In the order the buttons show them */
export const PROVIDERS: SyncProvider[] = ['googleDrive', 'folder'];

/** Where Fiets syncs through, as a sentence's end: "Google Drive (lyn@example.com)" */
export const accountText = (account: SyncAccount): string => {
  if (account.provider === 'folder') {
    return account.folder ?? 'a folder';
  }
  const name = PROVIDER_LABELS[account.provider];
  return account.accountName ? `${name} (${account.accountName})` : name;
};

/** The other devices, as a sentence */
export const devicesText = (devices: SyncDevice[]): string => {
  const others = devices.filter((device) => !device.thisDevice).length;
  if (others === 0) {
    return 'No other device syncs here yet. Turn syncing on there with the same storage.';
  }
  return others === 1 ? '1 other device syncs here.' : `${others} other devices sync here.`;
};

/** The profile's fields that differ between the two, as "label: this device's → synced" */
export const profileDifferences = (
  choice: ProfileChoice
): { label: string; thisDevice: string; synced: string }[] => {
  const show = (value: string | number | null, unit = '') =>
    value === null || value === '' ? '—' : `${value}${unit}`;
  const fields: { label: string; of: (p: UserProfile) => string }[] = [
    { label: 'Name', of: (p) => show(p.name) },
    {
      label: 'Weight',
      of: (p) => (p.weightKg === null ? '—' : formatWeight(p.weightKg, p.weightUnit)),
    },
    { label: 'FTP', of: (p) => show(p.ftp, ' W') },
    { label: 'Date format', of: (p) => p.dateFormat },
    { label: 'Weight unit', of: (p) => p.weightUnit },
  ];
  return fields
    .map(({ label, of }) => ({
      label,
      thisDevice: of(choice.thisDevice),
      synced: of(choice.synced),
    }))
    .filter((field) => field.thisDevice !== field.synced);
};
