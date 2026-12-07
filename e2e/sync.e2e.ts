import { mkdtempSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { SyncStatus } from '../src/sync/sync.models';
import { expect, test } from './support/fixtures';

test.describe('sync between devices', () => {
  test('is off at first, and offers what this build can connect', async ({ page, backend }) => {
    await page.goto('/profile/sync');

    await expect(page.getByRole('button', { name: 'A folder…' })).toBeVisible();
    // The e2e server has no client ids
    await expect(page.getByRole('button', { name: 'Google Drive' })).toHaveCount(0);
    const status = await backend.invoke<SyncStatus>('get_sync_status');
    expect(status.account).toBeNull();
  });

  test("a folder turns it on, writes this device's changes there, and turns off again", async ({
    page,
    backend,
    fileDialog,
  }) => {
    await backend.invoke('save_user_profile', {
      profile: { name: 'Rider', weightKg: null, ftp: 250, dateFormat: 'system', weightUnit: 'kg' },
    });
    const folder = mkdtempSync(join(tmpdir(), 'fiets-sync-'));
    await page.goto('/profile/sync');

    fileDialog.willPick(folder);
    await page.getByRole('button', { name: 'A folder…' }).click();

    await expect(page.getByText('Syncing through')).toBeVisible();
    await expect(page.getByText(folder)).toBeVisible();
    await expect(page.getByText(/No other device syncs here yet/)).toBeVisible();
    expect(readdirSync(join(folder, 'Fiets sync')).some((f) => f.endsWith('.changes.json'))).toBe(
      true
    );
    await expect(page.getByText('This device', { exact: true })).toBeVisible();

    await page.getByRole('button', { name: /^Rename / }).click();
    await page.getByRole('textbox', { name: 'Device name' }).fill('Test bench');
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByText('Test bench')).toBeVisible();
    const named = await backend.invoke<SyncStatus>('get_sync_status');
    expect(named.devices.map((device) => device.name)).toEqual(['Test bench']);

    await page.getByRole('button', { name: 'Turn off' }).click();

    await expect(page.getByRole('button', { name: 'A folder…' })).toBeVisible();
    const status = await backend.invoke<SyncStatus>('get_sync_status');
    expect(status.account).toBeNull();
  });
});
