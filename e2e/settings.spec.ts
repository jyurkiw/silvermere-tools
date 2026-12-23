// The Settings tab (smt serve --edit). It changes the test world's own smt.toml, which only
// this spec reads: the server has read it already. One test after the other.
import { readFileSync, writeFileSync } from 'node:fs';
import { test, expect, allowErrors } from './fixtures';

test.describe.configure({ mode: 'serial' });

const FILE = 'e2e/.world/smt.toml';
const file = () => readFileSync(FILE, 'utf8');
let before = '';
test.beforeAll(() => { before = file(); });
test.afterAll(() => { writeFileSync(FILE, before); });

async function settings(page) {
  await page.goto('/');
  await page.locator('#tabs a', { hasText: 'Settings' }).click();
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
  return page.locator('#settings');
}

test('it names the file, describes the settings and marks those of the command line', async ({ page }) => {
  const s = await settings(page);
  await expect(s.locator('.sub code')).toHaveText(/smt\.toml$/);
  await expect(s).toContainText('takes effect the next time smt serve is started');
  await expect(s).not.toContainText('server that is running');
  await expect(s.getByLabel('Which database').getByLabel('Database')).toHaveValue('sqlite');
  await expect(s.getByLabel('File', { exact: true })).toHaveValue(/world\.db$/);
  await expect(s.getByLabel('Host')).toHaveAccessibleDescription(/Default: localhost/);
  await expect(s.locator('.setting', { hasText: 'Listen on' })).toContainText('from the command line (--listen)');
  await expect(s.locator('.setting', { hasText: 'Host' })).not.toContainText('command line');
});

test('a setting is saved, and cleared again', async ({ page }) => {
  const s = await settings(page);
  await s.getByRole('button', { name: 'Save the settings' }).click();
  await expect(s.getByRole('status')).toHaveText('Nothing to save: no setting is different.');
  await s.getByLabel('Reload every').fill('300');
  await s.getByRole('button', { name: 'Save the settings' }).click();
  await expect(s.getByRole('status')).toContainText('Saved to');
  await expect(s.getByRole('status')).toContainText('the next time smt serve is started');
  expect(file()).toBe(before + '\n[web]\nreload = 300\n');
  await s.getByLabel('Reload every').fill('');
  await s.getByRole('button', { name: 'Save the settings' }).click();
  await expect(s.getByLabel('Reload every')).toHaveValue('');
  await expect.poll(file).not.toContain('reload');
});

test('a password is typed, kept and removed, and never comes back', async ({ page }) => {
  const answers: Promise<string>[] = [];
  page.on('response', (r) => { if (r.url().includes('/api/')) answers.push(r.text().catch(() => '')); });
  const s = await settings(page);
  const save = s.getByRole('button', { name: 'Save the settings' });
  const typed = s.getByLabel('New password');
  await expect(s.getByLabel('None is set')).toBeChecked();
  await expect(typed).toBeHidden();
  await s.getByLabel('Type one').check();
  await typed.fill('hunter2');
  await save.click();
  await expect(s.getByLabel('Keep the one that is set')).toBeChecked();
  expect(file()).toContain('password = "hunter2"');
  await page.reload();
  await expect(s.getByLabel('Keep the one that is set')).toBeChecked();
  expect(await page.content()).not.toContain('hunter2');
  await expect(typed).toHaveValue('');
  // another change keeps it
  await s.getByLabel('User').fill('sm');
  await save.click();
  await expect(s.getByRole('status')).toContainText('Saved to');
  expect(file()).toContain('password = "hunter2"');
  await s.getByLabel('Remove it').check();
  await save.click();
  await expect(s.getByLabel('None is set')).toBeChecked();
  expect(file()).not.toContain('hunter2');
  expect((await Promise.all(answers)).join()).not.toContain('hunter2');
});

test('an address other machines can reach is warned of', async ({ page }) => {
  const s = await settings(page);
  const note = s.getByText('refuses to start');
  await expect(note).not.toHaveClass('bad');
  await s.getByLabel('Listen on').fill('0.0.0.0:8470');
  await expect(note).toHaveClass('bad');
  await s.getByLabel('Listen on').fill('127.0.0.1:9000');
  await expect(note).not.toHaveClass('bad');
});

test('a refusal leaves the form as it was typed, and the file as it was', async ({ page }) => {
  allowErrors(page, /40[09]/);
  const s = await settings(page);
  const was = file();
  await s.getByLabel('Listen on').fill('nowhere');
  await s.getByRole('button', { name: 'Save the settings' }).click();
  await expect(s.getByRole('status')).toContainText('must be an address and port');
  await expect(s.getByLabel('Listen on')).toHaveValue('nowhere');
  expect(file()).toBe(was);
  // what's typed outlives a look at another tab
  await page.locator('#tabs a', { hasText: 'Items' }).click();
  await expect(s).toBeHidden();
  await page.locator('#tabs a', { hasText: 'Settings' }).click();
  await expect(s.getByLabel('Listen on')).toHaveValue('nowhere');
  // changed by hand meanwhile
  writeFileSync(FILE, was + '# by hand\n');
  await s.getByLabel('Listen on').fill('127.0.0.1:9000');
  await s.getByRole('button', { name: 'Save the settings' }).click();
  await expect(s.getByRole('status')).toContainText('has changed since this form was filled');
  expect(file()).toBe(was + '# by hand\n');
  await s.getByRole('button', { name: 'Read the file again' }).click();
  await expect(s.getByLabel('Listen on')).toHaveValue('');
});

for (const colorScheme of ['light', 'dark'] as const) {
  test(`it fits a narrow screen (${colorScheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const s = await settings(page);
    await page.setViewportSize({ width: 390, height: 800 });
    await expect(s.getByLabel('Host')).toBeVisible();
    expect(await s.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  });
}
