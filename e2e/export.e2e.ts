import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test, workoutFile } from './support/fixtures';

const exportFile = () => join(mkdtempSync(join(tmpdir(), 'fiets-export-')), 'export.zip');
const entries = (zip: string) =>
  execFileSync('unzip', ['-Z1', zip], { encoding: 'utf8' }).trim().split('\n');
const entry = (zip: string, name: string) =>
  execFileSync('unzip', ['-p', zip, name], { encoding: 'utf8' });

test.describe('data export', () => {
  for (const format of ['CSV', 'JSON', 'XML']) {
    test(`the library is in the zip as .zwo and as ${format}`, async ({
      page,
      backend,
      fileDialog,
    }) => {
      await backend.invoke('import_workout', { file: workoutFile('sweet-spot.zwo') });
      const zip = exportFile();
      await page.goto('/profile');
      await page.getByRole('tab', { name: 'Data' }).click();
      await expect(page).toHaveURL(/\/profile\/data$/);

      const option = page.getByRole('radio', { name: new RegExp(`^${format}`) });
      // The radio itself is hidden behind its label
      await page.locator('label').filter({ has: option }).click();
      await expect(option).toBeChecked();
      fileDialog.willPick(zip);
      await page.getByRole('button', { name: 'Export…' }).click();

      await expect(page.getByText('1 workout, 0 plans and 0 rides.')).toBeVisible();
      const names = entries(zip);
      const extension = format.toLowerCase();
      for (const table of ['profile', 'workouts', 'plans', 'rides']) {
        expect(names).toContain(`${table}.${extension}`);
      }
      expect(entry(zip, `workouts.${extension}`)).toContain('Sweet spot 2×10');
      const zwo = names.find((name) => name.endsWith('.zwo')) ?? '';
      expect(entry(zip, zwo)).toContain('<workout_file>');
    });
  }

  test('cancelling the dialog exports nothing', async ({ page, fileDialog }) => {
    await page.goto('/profile/data');

    await page.getByRole('button', { name: 'Export…' }).click();

    await expect.poll(() => fileDialog.opened).toBe(1);
    await expect(page.getByRole('button', { name: 'Export…' })).toBeEnabled();
    await expect(page.getByText('Your data was exported')).toHaveCount(0);
  });

  test("a file that can't be written says so", async ({ page, fileDialog }) => {
    const notAFolder = exportFile();
    writeFileSync(notAFolder, '');
    await page.goto('/profile/data');

    fileDialog.willPick(join(notAFolder, 'export.zip'));
    await page.getByRole('button', { name: 'Export…' }).click();

    await expect(page.getByText('Your data was not exported')).toBeVisible();
    expect(existsSync(join(notAFolder, 'export.zip'))).toBe(false);
  });
});
