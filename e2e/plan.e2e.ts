import type { Page } from '@playwright/test';
import type { PlannedWorkout } from '../src/plan/plan.models';
import type { SelectedWorkout, WorkoutSummary } from '../src/workout/workoutLibrary.models';
import { Backend } from './support/backend';
import { expect, test, workoutFile } from './support/fixtures';

test.describe('plans and the calendar', () => {
  test('a workout planned from the library is in the calendar today', async ({ page, backend }) => {
    const workout = await importSweetSpot(backend);
    await page.goto('/library');

    await page
      .getByRole('main')
      .getByRole('button', { name: /^Sweet spot 2×10/ })
      .click();
    await page.getByRole('dialog').getByRole('button', { name: 'Plan' }).click();
    const dialog = page.getByRole('dialog', { name: 'Plan a workout' });
    await expect(dialog.getByLabel('Workout')).toHaveValue(String(workout.id));
    await dialog.getByLabel('Note').fill('Before work');
    await dialog.getByRole('button', { name: 'Plan', exact: true }).click();
    await expect(dialog).toBeHidden();

    const plans = await plansToday(backend);
    expect(plans).toHaveLength(1);
    expect(plans[0]).toMatchObject({ workoutId: workout.id, note: 'Before work', rides: [] });
    await page.goto('/calendar');
    await expect(planEntry(page)).toBeVisible();
  });

  test("a plan's note is saved, and the plan is deleted once confirmed", async ({
    page,
    backend,
  }) => {
    await planToday(backend, await importSweetSpot(backend));
    await page.goto('/calendar');

    await planEntry(page).click();
    const drawer = page.getByRole('dialog');
    await drawer.getByLabel('Note').fill('Legs felt heavy');
    await drawer.getByRole('button', { name: 'Save note' }).click();
    await expect.poll(async () => (await plansToday(backend))[0]?.note).toBe('Legs felt heavy');

    await drawer.getByRole('button', { name: 'Delete' }).click();
    await page
      .getByRole('alertdialog', { name: 'Delete this plan?' })
      .getByRole('button', { name: 'Delete' })
      .click();

    await expect(planEntry(page)).toBeHidden();
    expect(await plansToday(backend)).toEqual([]);
  });

  test('Ride on a plan selects its workout, ridden for the plan', async ({ page, backend }) => {
    const plan = await planToday(backend, await importSweetSpot(backend));
    await page.goto('/calendar');

    await planEntry(page).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Ride' }).click();

    await expect(page).toHaveURL(/\/workout/);
    await expect(page.getByText('Sweet spot 2×10')).toBeVisible();
    await expect(page.getByText('Planned', { exact: true })).toBeVisible();
    await expect(page.getByText('Connect a trainer to start.')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Start' })).toBeDisabled();
    const selected = await backend.invoke<SelectedWorkout>('get_selected_workout');
    expect(selected).toMatchObject({ name: 'Sweet spot 2×10', plannedWorkoutId: plan.id });
  });
});

const importSweetSpot = (backend: Backend) =>
  backend.invoke<WorkoutSummary>('import_workout', { file: workoutFile('sweet-spot.zwo') });

const startOfToday = () => {
  const today = new Date();
  return new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime();
};

const DAY_MS = 24 * 60 * 60 * 1000;

const planToday = (backend: Backend, workout: WorkoutSummary) =>
  backend.invoke<PlannedWorkout>('plan_workout', {
    workoutId: workout.id,
    plannedFor: startOfToday(),
    note: null,
  });

const plansToday = (backend: Backend) =>
  backend.invoke<PlannedWorkout[]>('list_planned_workouts', {
    from: startOfToday(),
    to: startOfToday() + DAY_MS,
  });

/** The plan in the month view */
const planEntry = (page: Page) =>
  page.getByRole('main').getByRole('button', { name: /Sweet spot 2×10/ });
