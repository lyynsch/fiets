import { describe, expect, it } from 'vitest';
import { EMPTY_PROFILE } from '@/profile/profile.models';
import { accountText, devicesText, profileDifferences, SyncDevice } from './sync.models';

const device = (thisDevice: boolean): SyncDevice => ({
  id: thisDevice ? 'me' : `other-${Math.random()}`,
  name: 'Laptop',
  thisDevice,
  seenAt: null,
});

describe('accountText', () => {
  it('names the provider and whose storage it is', () => {
    expect(
      accountText({ provider: 'googleDrive', accountName: 'lyn@example.com', folder: null })
    ).toBe('Google Drive (lyn@example.com)');
    expect(accountText({ provider: 'googleDrive', accountName: null, folder: null })).toBe(
      'Google Drive'
    );
  });

  it('gives a folder as its path', () => {
    expect(accountText({ provider: 'folder', accountName: null, folder: '/home/lyn/iCloud' })).toBe(
      '/home/lyn/iCloud'
    );
  });
});

describe('devicesText', () => {
  it('counts the other devices', () => {
    expect(devicesText([device(true)])).toMatch(/No other device/);
    expect(devicesText([device(true), device(false)])).toBe('1 other device syncs here.');
    expect(devicesText([device(true), device(false), device(false), device(false)])).toBe(
      '3 other devices sync here.'
    );
  });
});

describe('profileDifferences', () => {
  it('lists only the fields that differ, empty ones as a dash', () => {
    const differences = profileDifferences({
      thisDevice: { ...EMPTY_PROFILE, name: 'Lyn', ftp: 250 },
      synced: { ...EMPTY_PROFILE, name: 'Lyn', ftp: null, weightKg: 70 },
    });

    expect(differences).toEqual([
      { label: 'Weight', thisDevice: '—', synced: '70 kg' },
      { label: 'FTP', thisDevice: '250 W', synced: '—' },
    ]);
  });

  it("writes each profile's weight in its own unit", () => {
    const differences = profileDifferences({
      thisDevice: { ...EMPTY_PROFILE, weightKg: 70, weightUnit: 'lb' },
      synced: { ...EMPTY_PROFILE, weightKg: 72 },
    });

    expect(differences).toEqual([
      { label: 'Weight', thisDevice: '154.3 lbs', synced: '72 kg' },
      { label: 'Weight unit', thisDevice: 'lb', synced: 'kg' },
    ]);
  });
});
