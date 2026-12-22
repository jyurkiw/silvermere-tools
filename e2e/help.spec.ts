// The Help tab: topics searched by words then text, colour codes drawn as spans, social actions.
import { test, expect } from './fixtures';

const rows = (page) => page.locator('#rows tbody tr');

test('topics list, and a search puts word matches before text matches', async ({ page }) => {
  await page.goto('/#/help');
  // the end mark is not a topic
  await expect(rows(page)).toHaveCount(2);
  await page.locator('[data-f=q]').fill('rest');
  await expect(page).toHaveURL(/q=rest/);
  await expect(rows(page)).toHaveCount(2);
  await expect(rows(page).nth(0)).toContainText('Rest Sleep');
  await expect(rows(page).nth(0)).toContainText('topic');
  await expect(rows(page).nth(1)).toContainText('Torches');
  await expect(rows(page).nth(1)).toContainText('A lit torch shows the way');
  await page.locator('[data-f=q]').fill('zzz');
  await expect(page.locator('#rows')).toContainText('Nothing matches');
});

test("a topic's text is drawn with coloured spans, never raw escapes", async ({ page }) => {
  await page.goto('/#/help');
  await rows(page).filter({ hasText: 'Rest Sleep' }).click();
  await expect(page).toHaveURL(/#\/help\/\d+$/);
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('Rest Sleep');
  await expect(d.locator('.term span.f1b', { hasText: 'Careful:' })).toBeVisible();
  const text = await d.locator('.term').innerText();
  expect(text).toContain('Use .rest.');
  expect(text).not.toContain('[1;31m');
  expect(text).not.toContain('\u001b');
});

test('social actions are a section of their own', async ({ page }) => {
  await page.goto('/#/help');
  await page.locator('[data-f=section]').selectOption('socials');
  await expect(page).toHaveURL(/section=socials/);
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('bow');
  await rows(page).first().click();
  await expect(page).toHaveURL(/#\/help\/s\d+\?/);
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('bow');
  await expect(d.locator('.card', { hasText: 'Takes' })).toContainText('a player');
  const row = d.locator('tr', { hasText: 'the target sees' });
  await expect(row.locator('.term span.f3b')).toContainText('bows to you.');
  await expect(d.locator('tr', { hasText: 'No target: you see' })).toContainText('You bow deeply.');
});

test('the jump box finds topics and social actions', async ({ page }) => {
  await page.goto('/#/items');
  await page.locator('#jump').fill('torch');
  await expect(page.locator('#jump-results li').first()).toContainText('Torches');
  await page.locator('#jump').press('Enter');
  await expect(page).toHaveURL(/#\/help\/\d+$/);
  await expect(page.locator('#detail h1')).toHaveText('Torches');
  await page.locator('#jump').fill('bow');
  await expect(page.locator('#jump-results li').first()).toContainText('bow');
  await page.locator('#jump').press('Enter');
  await expect(page).toHaveURL(/#\/help\/s\d+$/);
  await expect(page.locator('#detail h1')).toHaveText('bow');
});
