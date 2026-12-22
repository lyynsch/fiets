import type { Page } from '@playwright/test';
import type { WorkoutDetail, WorkoutSummary } from '../src/workout/workoutLibrary.models';
import { Backend } from './support/backend';
import { SAMPLE_WORKOUT, expect, test, workoutFile } from './support/fixtures';

test.describe('library', () => {
  test('an empty library offers to make or import a workout', async ({ page }) => {
    await page.goto('/library');

    await expect(page.getByText('No workouts yet')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Import' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'New workout' })).toBeVisible();
  });

  test('importing a .zwo file reads its name and blocks and opens it', async ({
    page,
    backend,
    fileDialog,
  }) => {
    fileDialog.willPick(workoutFile('sweet-spot.zwo'));
    await page.goto('/library');

    await page.getByRole('button', { name: 'Import' }).click();

    const drawer = page.getByRole('dialog');
    await expect(drawer.getByText('Sweet spot 2×10')).toBeVisible();
    await expect(stat(drawer, 'Duration')).toHaveText('45:00');
    await expect(stat(drawer, 'Blocks')).toHaveText('3');
    const [stored] = await backend.invoke<WorkoutSummary[]>('list_workouts');
    expect(stored).toMatchObject({ name: 'Sweet spot 2×10', durationMs: 2_700_000 });
    const detail = await backend.invoke<WorkoutDetail>('get_workout', { id: stored.id });
    expect(detail.blocks).toEqual([
      { type: 'ramp', duration_ms: 600_000, power_low: 0.4, power_high: 0.75, cadence: null },
      {
        type: 'interval',
        repeat: 2,
        on_duration_ms: 600_000,
        on_power: 0.9,
        on_cadence: null,
        off_duration_ms: 300_000,
        off_power: 0.5,
        off_cadence: null,
      },
      { type: 'ramp', duration_ms: 300_000, power_low: 0.6, power_high: 0.3, cadence: null },
    ]);

    await drawer.getByRole('button', { name: 'Close' }).click();
    await expect(workoutCard(page, 'Sweet spot 2×10')).toBeVisible();
  });

  test("a file's text events are its cues, shown with their blocks and kept by the editor", async ({
    page,
    backend,
    fileDialog,
  }) => {
    fileDialog.willPick(workoutFile('cues.zwo'));
    await page.goto('/library');

    await page.getByRole('button', { name: 'Import' }).click();

    const drawer = page.getByRole('dialog');
    for (const message of ['Settle in', 'Over!', 'Last one']) {
      await expect(drawer.getByText(message, { exact: true })).toBeVisible();
    }
    const [{ id }] = await backend.invoke<WorkoutSummary[]>('list_workouts');
    expect((await backend.invoke<WorkoutDetail>('get_workout', { id })).cues).toEqual([
      { block: 0, offsetMs: 0, message: 'Settle in', durationMs: null },
      { block: 1, offsetMs: 0, message: 'Over!', durationMs: null },
      { block: 1, offsetMs: 180_000, message: 'Last one', durationMs: 5_000 },
    ]);

    await page.goto(`/library/${id}/edit`);
    await expect(page.getByText('Settle in', { exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Move down' }).first().click();
    await page.getByRole('button', { name: 'Save' }).click();

    await expect(page.getByRole('dialog').getByText('Over-unders with cues')).toBeVisible();
    expect((await backend.invoke<WorkoutDetail>('get_workout', { id })).cues).toEqual([
      { block: 0, offsetMs: 0, message: 'Over!', durationMs: null },
      { block: 0, offsetMs: 180_000, message: 'Last one', durationMs: 5_000 },
      { block: 1, offsetMs: 0, message: 'Settle in', durationMs: null },
    ]);
  });

  test('a file without a name is named after the file', async ({ page, fileDialog }) => {
    fileDialog.willPick(SAMPLE_WORKOUT);
    await page.goto('/library');

    await page.getByRole('button', { name: 'Import' }).click();

    const drawer = page.getByRole('dialog');
    await expect(drawer.getByText('sample', { exact: true })).toBeVisible();
    await expect(stat(drawer, 'Duration')).toHaveText('52:30');
    await expect(stat(drawer, 'Blocks')).toHaveText('9');
  });

  test('importing the same file again finds the workout already there', async ({
    page,
    backend,
    fileDialog,
  }) => {
    await backend.invoke('import_workout', { file: workoutFile('sweet-spot.zwo') });
    fileDialog.willPick(workoutFile('sweet-spot.zwo'));
    await page.goto('/library');

    await page.getByRole('button', { name: 'Import' }).click();

    await expect(page.getByRole('dialog').getByText('Sweet spot 2×10')).toBeVisible();
    expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toHaveLength(1);
  });

  for (const { file, problem } of [
    { file: 'broken.zwo', problem: /The workout file is not valid XML/ },
    { file: 'unknown-block.zwo', problem: "Line 5: Fiets can't run <SolidState> blocks." },
  ]) {
    test(`a file the parser rejects (${file}) says why and adds nothing`, async ({
      page,
      backend,
      fileDialog,
    }) => {
      fileDialog.willPick(workoutFile(file));
      await page.goto('/library');

      await page.getByRole('button', { name: 'Import' }).click();

      const toast = page.getByRole('status').filter({ hasText: 'Failed to import the workout' });
      await expect(toast).toBeVisible();
      await expect(toast).toContainText(problem);
      await expect(page.getByText('No workouts yet')).toBeVisible();
      expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toEqual([]);
    });
  }

  test('cancelling the file dialog imports nothing', async ({ page, backend, fileDialog }) => {
    await page.goto('/library');

    await page.getByRole('button', { name: 'Import' }).click();

    await expect.poll(() => fileDialog.opened).toBe(1);
    await expect(page.getByText('No workouts yet')).toBeVisible();
    expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toEqual([]);
  });

  test('a block can hold a resistance instead of a power', async ({ page, backend }) => {
    const { id } = await backend.invoke<WorkoutSummary>('import_workout', {
      file: workoutFile('sweet-spot.zwo'),
    });
    await page.goto(`/library/${id}/edit`);

    await page.getByLabel('Type of block 2').selectOption('Resistance');
    const resistance = page.getByLabel('Resistance', { exact: true });
    await resistance.fill('60');
    await resistance.blur();
    await page.getByRole('button', { name: 'Save' }).click();

    await expect(page.getByRole('dialog').getByText('30:00 at 60 %, ERG off')).toBeVisible();
    const { blocks } = await backend.invoke<WorkoutDetail>('get_workout', { id });
    expect(blocks[1]).toEqual({
      type: 'resistance',
      duration_ms: 1_800_000,
      percent: 60,
      cadence: null,
    });
  });

  test('a workout made in the editor is saved with its blocks, category and tags', async ({
    page,
    backend,
  }) => {
    await page.goto('/library');
    await page.getByRole('button', { name: 'New workout' }).click();
    await expect(page.getByRole('heading', { name: 'New workout' })).toBeVisible();

    await page.getByLabel('Name').fill('Threshold 5×1');
    await page.getByLabel('Category').selectOption({ label: 'Threshold' });
    await page.getByPlaceholder('Add a tag, optional').fill('e2e');
    await page.getByPlaceholder('Add a tag, optional').press('Enter');
    await addBlock(page, 'Steady');
    await addBlock(page, 'Intervals');
    await page.getByRole('button', { name: 'Save' }).click();

    const drawer = page.getByRole('dialog');
    await expect(drawer.getByText('Threshold 5×1')).toBeVisible();
    await expect(stat(drawer, 'Duration')).toHaveText('15:00');
    const [stored] = await backend.invoke<WorkoutSummary[]>('list_workouts');
    expect(stored).toMatchObject({ name: 'Threshold 5×1', category: 'threshold', tags: ['e2e'] });
    const detail = await backend.invoke<WorkoutDetail>('get_workout', { id: stored.id });
    expect(detail.blocks.map((block) => block.type)).toEqual(['steadyState', 'interval']);
  });

  test("the editor won't save a workout without a name", async ({ page, backend }) => {
    await page.goto('/library/new');
    await addBlock(page, 'Steady');

    await page.getByRole('button', { name: 'Save' }).click();

    await expect(page.getByText('Fix the marked fields to save the workout.')).toBeVisible();
    expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toEqual([]);
  });

  test("editing a workout's power changes what is stored", async ({ page, backend }) => {
    const { id } = await createWorkout(backend, 'Tempo 20', 'tempo', [steady(1_200_000, 0.8)]);
    await page.goto(`/library/${id}/edit`);

    const power = page.getByRole('spinbutton', { name: 'Power' });
    await expect(power).toHaveValue('80');
    await power.fill('85');
    await page.getByRole('button', { name: 'Save' }).click();

    await expect(page.getByRole('dialog').getByText('Tempo 20')).toBeVisible();
    const detail = await backend.invoke<WorkoutDetail>('get_workout', { id });
    expect(detail.blocks).toEqual([steady(1_200_000, 0.85)]);
  });

  test('a workout is renamed in its drawer', async ({ page, backend }) => {
    const { id } = await createWorkout(backend, 'Old name', null, [steady(600_000, 0.6)]);
    await page.goto('/library');

    await workoutCard(page, 'Old name').click();
    const drawer = page.getByRole('dialog');
    await drawer.getByRole('button', { name: 'Rename workout' }).click();
    await drawer.getByLabel('Workout name').fill('New name');
    await drawer.getByLabel('Workout name').press('Enter');

    await expect(drawer.getByText('New name')).toBeVisible();
    await expect
      .poll(async () => (await backend.invoke<WorkoutDetail>('get_workout', { id })).name)
      .toBe('New name');
    await drawer.getByRole('button', { name: 'Close' }).click();
    await expect(workoutCard(page, 'New name')).toBeVisible();
  });

  test('a workout is deleted only once confirmed', async ({ page, backend }) => {
    await createWorkout(backend, 'To delete', null, [steady(600_000, 0.6)]);
    await page.goto('/library');
    await workoutCard(page, 'To delete').click();

    await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
    const confirm = page.getByRole('alertdialog', { name: 'Delete To delete?' });
    await confirm.getByRole('button', { name: 'Cancel' }).click();
    expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toHaveLength(1);

    await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
    await confirm.getByRole('button', { name: 'Delete' }).click();

    await expect(page.getByText('No workouts yet')).toBeVisible();
    expect(await backend.invoke<WorkoutSummary[]>('list_workouts')).toEqual([]);
  });

  test('the library is searched by name and filtered by category', async ({ page, backend }) => {
    await createWorkout(backend, 'Recovery spin', 'recovery', [steady(1_800_000, 0.5)]);
    await createWorkout(backend, 'Sweet spot 3×12', 'sweetSpot', [steady(2_160_000, 0.9)]);
    await createWorkout(backend, 'VO2 5×3', 'vo2Max', [steady(900_000, 1.2)]);
    await page.goto('/library');
    await expect(workoutCard(page, 'VO2 5×3')).toBeVisible();

    await page.getByPlaceholder('Search by name').fill('sweet');
    await expect(workoutCards(page)).toHaveText([/Sweet spot 3×12/]);

    await page.getByPlaceholder('Search by name').fill('');
    await page.getByLabel('Category', { exact: true }).selectOption('vo2Max');
    await expect(workoutCards(page)).toHaveText([/VO2 5×3/]);

    await page.getByLabel('Category', { exact: true }).selectOption('endurance');
    await expect(page.getByText('No workouts match')).toBeVisible();
  });
});

/** A stat's value in a drawer: the Duration or Blocks next to its label */
const stat = (scope: ReturnType<Page['getByRole']>, label: string) =>
  scope.getByText(label, { exact: true }).locator('xpath=following-sibling::*[1]');

/** The library's cards (or rows), each a button named after its workout */
const workoutCards = (page: Page) => page.getByRole('main').getByRole('listitem');

const workoutCard = (page: Page, name: string) =>
  page.getByRole('main').getByRole('button', { name: new RegExp(`^${name}`) });

const addBlock = async (page: Page, type: string) => {
  await page.getByRole('button', { name: 'Add block' }).click();
  await page.getByRole('menuitem', { name: type }).click();
};

const steady = (durationMs: number, power: number) => ({
  type: 'steadyState',
  duration_ms: durationMs,
  power,
  cadence: null,
});

/** Adds a workout through the real `create_workout`, as the editor would */
const createWorkout = (
  backend: Backend,
  name: string,
  category: string | null,
  blocks: Record<string, unknown>[]
) =>
  backend.invoke<WorkoutSummary>('create_workout', {
    name,
    blocks,
    cues: [],
    category,
    tags: [],
  });
