// The Packs tab: the list, a pack's README and its pack.toml. The changes are to the pack
// `anvil`, which only this spec looks into; one test after the other.
import { readFileSync, writeFileSync } from 'node:fs';
import { test, expect, allowErrors } from './fixtures';

test.describe.configure({ mode: 'serial' });

const FILE = 'e2e/.world/scripts/packs/anvil/pack.toml';
const file = () => readFileSync(FILE, 'utf8');
let before = '';
test.beforeAll(() => { before = file(); });
test.afterAll(() => { writeFileSync(FILE, before); });

test('the packs are listed, and one is opened from the list', async ({ page }) => {
  await page.goto('/');
  await page.locator('#tabs').getByRole('link', { name: 'Packs2' }).click();
  await expect(page.locator('#rows tbody tr')).toHaveCount(2);
  await expect(page.locator('#rows tr', { hasText: 'anvil' })).toContainText('no README');
  await page.locator('#rows tr', { hasText: 'forge' }).click();
  await expect(page).toHaveURL(/#\/packs\/forge$/);
  await expect(page.locator('#detail h1')).toHaveText('forge');
  await page.locator('#detail').getByRole('link', { name: 'anvil' }).click();
  await expect(page.locator('#detail h1')).toHaveText('anvil');
  await expect(page.locator('#detail')).toContainText('This pack has no README.md.');
});

test('a README is rendered, and its own HTML is only text', async ({ page }) => {
  await page.goto('/#/packs/forge');
  const readme = page.locator('.readme');
  await expect(readme.getByRole('heading', { name: 'The forge' })).toBeVisible();
  await expect(readme.locator('table td').first()).toHaveText('bone key');
  await expect(readme.locator('pre code')).toContainText('sm.define.item');
  await expect(readme.getByRole('link', { name: 'the site' })).toHaveAttribute('href', 'https://example.com/');
  await expect(readme).toContainText('<img src=x onerror=');
  await expect(readme.locator('img')).toHaveCount(0);
});

test('pack.toml is changed, and the page says so', async ({ page }) => {
  await page.goto('/#/packs/anvil');
  const card = page.getByRole('region', { name: 'pack.toml' });
  const text = card.getByRole('textbox', { name: 'pack.toml' });
  await expect(text).toHaveValue(before);
  await card.getByRole('button', { name: 'Save pack.toml' }).click();
  await expect(card.getByRole('status')).toHaveText('Nothing to save: the text is the same.');
  const now = before.replace('weight = 90', 'weight = 100').replace('0.1.0', '0.1.1');
  await text.fill(now);
  await card.getByRole('button', { name: 'Save pack.toml' }).click();
  await expect(card.getByRole('status')).toContainText('Saved to');
  await expect(text).toHaveValue(now);
  await expect(page.locator('#detail .sub')).toHaveText('version 0.1.1');
  await expect(page.locator('#rows tr', { hasText: 'anvil' })).toContainText('0.1.1');
  expect(file()).toBe(now);
});

test('a refusal keeps what was typed, over other tabs too', async ({ page }) => {
  allowErrors(page, /40[09]/);
  await page.goto('/#/packs/anvil');
  const card = page.getByRole('region', { name: 'pack.toml' });
  const text = card.getByRole('textbox', { name: 'pack.toml' });
  const save = card.getByRole('button', { name: 'Save pack.toml' });
  const was = file();
  await text.fill('name = ');
  await save.click();
  await expect(card.getByRole('status')).toContainText('nothing was saved: line 1');
  await page.locator('#tabs a', { hasText: 'Items' }).click();
  await expect(page.locator('#rows')).toContainText('longsword');
  await page.goto('/#/packs/anvil');
  await expect(text).toHaveValue('name = ');
  expect(file()).toBe(was);
  // changed by hand meanwhile
  writeFileSync(FILE, was + '# by hand\n');
  await text.fill(was + '# here\n');
  await save.click();
  await expect(card.getByRole('status')).toContainText('has changed since this form was filled');
  await card.getByRole('button', { name: 'Read the file again' }).click();
  await expect(text).toHaveValue(was + '# by hand\n');
});

for (const colorScheme of ['light', 'dark'] as const) {
  test(`it fits a narrow screen (${colorScheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await page.setViewportSize({ width: 390, height: 800 });
    for (const pack of ['forge', 'anvil']) {
      await page.goto(`/#/packs/${pack}`);
      await expect(page.locator('#detail h1')).toHaveText(pack);
      expect(await page.locator('#detail').evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
    }
  });
}
