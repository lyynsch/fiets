import { defineConfig, devices } from '@playwright/test';

/**
 * The e2e tests (e2e/): the frontend from Vite's dev server in Chromium, against the real
 * backend (one `fiets-e2e` per test, see e2e/support/backend.ts). `npm run test:e2e`.
 */
export default defineConfig({
  testDir: 'e2e',
  testMatch: '**/*.e2e.ts',
  globalSetup: './e2e/support/globalSetup.ts',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? 'github' : [['list'], ['html', { open: 'never' }]],
  use: {
    baseURL: 'http://localhost:1430',
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
  webServer: {
    // Not 1420, where `tauri dev` from another checkout may be serving other code.
    command: 'npm run dev -- --port 1430 --strictPort',
    url: 'http://localhost:1430',
    reuseExistingServer: !process.env.CI,
  },
});
