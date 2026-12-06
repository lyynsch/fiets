/** `SyncProviderDto` in src-tauri/src/ipc/sync.rs: where the devices meet */
export type SyncProvider = 'dropbox' | 'googleDrive' | 'oneDrive' | 'folder';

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
  /** The other devices that sync through the storage */
  devices: number;
  /** Changes whenever another device's changes were written here */
  revision: number;
}

export interface SyncAccount {
  provider: SyncProvider;
  accountName: string | null;
  folder: string | null;
}

export const PROVIDER_LABELS: Record<SyncProvider, string> = {
  dropbox: 'Dropbox',
  googleDrive: 'Google Drive',
  oneDrive: 'OneDrive',
  folder: 'A folder',
};

/** In the order the buttons show them */
export const PROVIDERS: SyncProvider[] = ['dropbox', 'googleDrive', 'oneDrive', 'folder'];

/** Where Fiets syncs through, as a sentence's end: "Dropbox (lyn@example.com)" */
export const accountText = (account: SyncAccount): string => {
  if (account.provider === 'folder') {
    return account.folder ?? 'a folder';
  }
  const name = PROVIDER_LABELS[account.provider];
  return account.accountName ? `${name} (${account.accountName})` : name;
};

/** The other devices, as a sentence */
export const devicesText = (devices: number): string => {
  if (devices === 0) {
    return 'No other device syncs here yet. Turn syncing on there with the same storage.';
  }
  return devices === 1 ? '1 other device syncs here.' : `${devices} other devices sync here.`;
};
