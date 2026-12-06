import type { Locator, Page } from '@playwright/test';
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

  test('a plan dragged to another day moves there, at the same time of day', async ({
    page,
    backend,
  }) => {
    // Next month's days, which are never over and are all in its month view.
    const now = new Date();
    const at = (day: number, hours = 0) =>
      new Date(now.getFullYear(), now.getMonth() + 1, day, hours).getTime();
    const workout = await importSweetSpot(backend);
    const plan = await backend.invoke<PlannedWorkout>('plan_workout', {
      workoutId: workout.id,
      plannedFor: at(10, 7),
      note: null,
    });
    await page.goto('/calendar');
    await page.getByRole('button', { name: 'Next month' }).click();

    const day = await page.evaluate((ms) => new Date(ms).toLocaleDateString(), at(12));
    await drag(
      page,
      planEntry(page),
      page.getByRole('button', { name: `Plan a workout on ${day}` })
    );

    await expect
      .poll(async () =>
        (
          await backend.invoke<PlannedWorkout[]>('list_planned_workouts', {
            from: at(1),
            to: at(32),
          })
        ).map(({ id, plannedFor }) => ({ id, plannedFor }))
      )
      .toEqual([{ id: plan.id, plannedFor: at(12, 7) }]);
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

/** Drags `from` onto `to` in small steps, as dnd-kit starts a drag only after a few pixels */
const drag = async (page: Page, from: Locator, to: Locator) => {
  const [a, b] = [await from.boundingBox(), await to.boundingBox()];
  if (!a || !b) {
    throw new Error('Nothing to drag, or nowhere to drop it');
  }
  await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(a.x + a.width / 2 + 10, a.y + a.height / 2, { steps: 5 });
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 10 });
  await page.mouse.up();
};
