import type { UserProfile } from '../src/profile/profile.models';
import type { SelectedWorkout, WorkoutSummary } from '../src/workout/workoutLibrary.models';
import { expect, test, workoutFile } from './support/fixtures';

test.describe('profile', () => {
  test('the FTP is saved and still there after a reload', async ({ page, backend }) => {
    await page.goto('/profile');

    await page.getByRole('button', { name: 'Edit ftp' }).click();
    await page.getByRole('spinbutton', { name: 'FTP' }).fill('260');
    await page.getByRole('button', { name: 'Save' }).click();

    await expect(page.getByText('260 W')).toBeVisible();
    const profile = await backend.invoke<UserProfile>('get_user_profile');
    expect(profile.ftp).toBe(260);
    await page.reload();
    await expect(page.getByText('260 W')).toBeVisible();
  });

  test("an FTP out of range can't be saved", async ({ page, backend }) => {
    await page.goto('/profile');

    await page.getByRole('button', { name: 'Edit ftp' }).click();
    await page.getByRole('spinbutton', { name: 'FTP' }).fill('5000');

    await expect(page.getByText('10 to 800 W')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Save' })).toBeDisabled();
    expect(await backend.invoke<UserProfile | null>('get_user_profile')).toBeNull();
  });

  test("the intervals.icu card says this build can't connect", async ({ page }) => {
    await page.goto('/profile');
    await page.getByRole('tab', { name: 'Sync' }).click();

    await expect(page).toHaveURL(/\/profile\/sync$/);

    await expect(
      page.getByText(/This build of Fiets can't connect to intervals.icu/)
    ).toBeVisible();
  });

  test("Ride from the library is ready at the profile's FTP", async ({ page, backend }) => {
    await backend.invoke('save_user_profile', {
      profile: { name: 'Rider', weightKg: null, ftp: 250, dateFormat: 'system', weightUnit: 'kg' },
    });
    const workout = await backend.invoke<WorkoutSummary>('import_workout', {
      file: workoutFile('sweet-spot.zwo'),
    });
    await page.goto('/library');

    await page
      .getByRole('main')
      .getByRole('button', { name: /^Sweet spot 2×10/ })
      .click();
    await page.getByRole('dialog').getByRole('button', { name: 'Ride' }).click();

    await expect(page.getByText('Sweet spot 2×10')).toBeVisible();
    await expect(page.getByText('FTP from your profile')).toBeVisible();
    const ftp = page
      .getByRole('button', { name: 'Change the FTP for this ride' })
      .locator('xpath=preceding-sibling::*[1]');
    await expect(ftp).toHaveText('250 W');
    await expect(page.getByRole('button', { name: 'Start' })).toBeDisabled();
    const selected = await backend.invoke<SelectedWorkout>('get_selected_workout');
    expect(selected).toMatchObject({ id: workout.id, plannedWorkoutId: null });
  });
});
