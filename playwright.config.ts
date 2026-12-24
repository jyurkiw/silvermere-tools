// Browser tests of `smt serve`: e2e/README.md.
import { defineConfig, devices } from '@playwright/test';

const PORT = Number(process.env.PW_PORT ?? 8472);
const CI = !!process.env.CI;

export default defineConfig({
  testDir: 'e2e',
  outputDir: 'e2e/results',
  fullyParallel: true,
  forbidOnly: CI,
  retries: CI ? 1 : 0,
  reporter: CI ? [['list'], ['html', { outputFolder: 'e2e/report', open: 'never' }]] : 'list',
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    // headless, in a browser of its own with a throwaway profile
    headless: true,
    // locally the installed Chrome (no browser download); in CI Playwright's Chromium
    channel: process.env.PW_CHANNEL ?? (CI ? undefined : 'chrome'),
    viewport: { width: 1500, height: 900 },
    trace: 'retain-on-failure',
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'], viewport: { width: 1500, height: 900 } } }],
  // writes the test world, then serves it
  webServer: {
    command: `node e2e/serve.mjs ${PORT}`,
    url: `http://127.0.0.1:${PORT}/api/meta`,
    timeout: 600_000,
    reuseExistingServer: false,
    stdout: 'ignore',
    stderr: 'pipe',
  },
});
