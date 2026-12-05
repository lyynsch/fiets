import { test as base, expect } from '@playwright/test';
import path from 'node:path';
import { Backend, ROOT } from './backend';
import { installTauriShim } from './tauriShim';

/** The workout files the tests import, in e2e/workouts/ */
export const workoutFile = (name: string) => path.join(ROOT, 'e2e', 'workouts', name);

/** The sample workout the app ships with (`assets/workouts/sample.xml`) */
export const SAMPLE_WORKOUT = path.join(ROOT, 'assets', 'workouts', 'sample.xml');

/**
 * The OS's file dialog: a test says what the rider picks before the app asks. Without a pick
 * the rider cancels.
 */
export class FileDialog {
  private picks: string[] = [];
  /** How often the app asked */
  opened = 0;

  /** The rider picks `file` the next time the app asks */
  willPick(file: string): void {
    this.picks.push(file);
  }

  next(): string | null {
    this.opened += 1;
    return this.picks.shift() ?? null;
  }
}

interface Fixtures {
  /** This test's backend, with an empty database */
  backend: Backend;
  fileDialog: FileDialog;
  /** The links the app opened in the rider's browser */
  openedUrls: string[];
}

/**
 * Playwright's `test` with a real backend per test: the page runs the frontend from Vite's
 * server, with every command going to its own `fiets-e2e`.
 */
export const test = base.extend<Fixtures>({
  // Playwright reads the fixtures a fixture uses from its first parameter, so it is a pattern.
  // eslint-disable-next-line no-empty-pattern
  backend: async ({}, use, testInfo) => {
    const backend = await Backend.start();
    await use(backend);
    await backend.stop();
    if (testInfo.status !== testInfo.expectedStatus) {
      await testInfo.attach('backend log', { body: backend.log(), contentType: 'text/plain' });
    }
  },
  // eslint-disable-next-line no-empty-pattern
  fileDialog: async ({}, use) => {
    await use(new FileDialog());
  },
  // eslint-disable-next-line no-empty-pattern
  openedUrls: async ({}, use) => {
    await use([]);
  },
  page: async ({ page, backend, fileDialog, openedUrls }, use) => {
    await page.exposeFunction('__e2eOpenFileDialog', () => fileDialog.next());
    await page.exposeFunction('__e2eOpenUrl', (args: { path?: string }) => {
      openedUrls.push(String(args.path));
    });
    await page.addInitScript(installTauriShim, backend.url);
    await use(page);
  },
});

export { expect };
