import type { Page } from '@playwright/test';
import type { BuiltInWorkout } from '../src/library/builtIn.models';
import type { PlannedWorkout } from '../src/plan/plan.models';
import type {
  SelectedWorkout,
  WorkoutDetail,
  WorkoutSummary,
} from '../src/workout/workoutLibrary.models';
import { Backend } from './support/backend';
import { expect, test } from './support/fixtures';

const MINUTE = 60_000;

test.describe('built-in workouts', () => {
  test('a built-in workout is made again for the length picked, then saved at it', async ({
    page,
    backend,
  }) => {
    await page.goto('/library');
    await page.getByRole('tab', { name: 'Fiets workouts' }).click();
    await expect(page.getByRole('heading', { name: 'Sprint', exact: true })).toBeVisible();

    await builtInCard(page, 'VO2max intervals').click();
    const drawer = page.getByRole('dialog');
    await expect(drawer.getByText('5 × 4 min at 115 %')).toBeVisible();
    await length(drawer.page()).press('ArrowRight');

    await expect(drawer.getByText('1 h 15', { exact: true })).toBeVisible();
    const longer = await backend.invoke<BuiltInWorkout>('get_built_in_workout', {
      builtInId: 'vo2max',
      minutes: 75,
    });
    expect(longer.durationMs).toBe(75 * MINUTE);
    await expect(drawer.getByText('1:15:00')).toBeVisible();

    await drawer.getByRole('button', { name: 'Save to library' }).click();
    await expect
      .poll(() => backend.invoke<WorkoutSummary[]>('list_workouts'))
      .toEqual([
        expect.objectContaining({
          name: 'VO2max intervals',
          durationMs: 75 * MINUTE,
          category: 'vo2Max',
          builtIn: expect.objectContaining({ builtInId: 'vo2max', minutes: 75 }),
        }),
      ]);
  });

  test("a saved one's length changes in the library, until its blocks are edited", async ({
    page,
    backend,
  }) => {
    const saved = await backend.invoke<WorkoutSummary>('save_built_in_workout', {
      builtInId: 'sweet-spot',
      minutes: 60,
    });
    await page.goto(`/library?workout=${saved.id}`);

    const drawer = page.getByRole('dialog');
    await expect(drawer.getByText('1 h', { exact: true })).toBeVisible();
    await length(page).press('ArrowRight');

    await expect.poll(async () => (await workout(backend, saved.id)).durationMs).toBe(75 * MINUTE);
    await expect(drawer.getByText('1 h 15', { exact: true })).toBeVisible();

    const edited = await workout(backend, saved.id);
    await backend.invoke('update_workout', {
      id: saved.id,
      name: edited.name,
      blocks: edited.blocks.slice(1),
      cues: [],
      category: edited.category,
      tags: [],
    });
    expect((await workout(backend, saved.id)).builtIn).toBeNull();
    await page.goto(`/library?workout=${saved.id}`);
    await expect(page.getByRole('dialog').getByText('Duration')).toBeVisible();
    await expect(page.getByRole('dialog').getByRole('slider')).toHaveCount(0);
  });

  test("a planned one is the plan's own, its length changed from the calendar", async ({
    page,
    backend,
  }) => {
    await page.goto('/library');
    await page.getByRole('tab', { name: 'Fiets workouts' }).click();
    await builtInCard(page, 'Threshold intervals').click();
    await page.getByRole('dialog').getByRole('button', { name: 'Plan' }).click();
    const dialog = page.getByRole('dialog', { name: 'Plan a workout' });
    await expect(dialog.getByText('Threshold intervals, 1 h')).toBeVisible();
    await dialog.getByRole('button', { name: 'Plan', exact: true }).click();
    await expect(dialog).toBeHidden();

    const [plan] = await plans(backend);
    expect(plan).toMatchObject({
      workoutName: 'Threshold intervals',
      workoutInLibrary: false,
      workoutBuiltIn: { builtInId: 'threshold', minutes: 60 },
    });
    expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toEqual([]);

    await page.goto('/calendar');
    await page
      .getByRole('main')
      .getByRole('button', { name: /Threshold intervals/ })
      .click();
    await length(page).press('ArrowLeft');

    await expect.poll(async () => (await plans(backend))[0].workoutBuiltIn?.minutes).toBe(45);
  });

  test('Ride on a built-in workout selects it at the length picked', async ({ page, backend }) => {
    await page.goto('/library');
    await page.getByRole('tab', { name: 'Fiets workouts' }).click();
    await builtInCard(page, 'Endurance').click();
    await length(page).press('ArrowRight');
    await expect(page.getByRole('dialog').getByText('1 h 15', { exact: true })).toBeVisible();

    await page.getByRole('dialog').getByRole('button', { name: 'Ride' }).click();

    await expect(page).toHaveURL(/\/workout$/);
    await expect
      .poll(() => backend.invoke<SelectedWorkout | null>('get_selected_workout'))
      .toMatchObject({ name: 'Endurance', plannedWorkoutId: null });
    const selected = await backend.invoke<SelectedWorkout>('get_selected_workout');
    expect((await workout(backend, selected.id ?? 0)).durationMs).toBe(75 * MINUTE);
    expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toEqual([]);
  });
});

const builtInCard = (page: Page, name: string) =>
  page.getByRole('main').getByRole('button', { name: new RegExp(`^${name} Lengths`) });

/** The drawer's length slider */
const length = (page: Page) => page.getByRole('dialog').getByRole('slider');

const workout = (backend: Backend, id: number) =>
  backend.invoke<WorkoutDetail>('get_workout', { id });

const plans = (backend: Backend) =>
  backend.invoke<PlannedWorkout[]>('list_planned_workouts', { from: 0, to: 8_640_000_000_000_000 });
