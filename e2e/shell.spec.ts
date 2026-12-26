// The frame around every tab: header, tabs, routing, the jump box and Reload.
import { test, expect } from './fixtures';

test('the header and tabs show the world', async ({ page }) => {
  await page.goto('/');
  await expect(page).toHaveTitle('silvermere world');
  const icon = await page.request.get('/favicon.svg');
  expect(icon.ok()).toBe(true);
  expect(icon.headers()['content-type']).toContain('image/svg+xml');
  await expect(page.locator('link[rel=icon]')).toHaveAttribute('href', '/favicon.svg');
  await expect(page.locator('#source')).not.toBeEmpty();
  await expect(page.locator('#loaded')).toContainText('rooms from MudPlay set');
  const tabs = page.locator('#tabs');
  for (const [label, count] of [['Items', '5'], ['Gangs', '2'], ['Monsters', '2'], ['Rooms', '6'], ['Classes', '1'], ['Races', '2'], ['Spells', '2'], ['Shops', '2'], ['Characters', '3'], ['Help', '2'], ['Packs', '2']]) {
    await expect(tabs.getByRole('link', { name: `${label}${count}` })).toBeVisible();
  }
  await expect(tabs.getByRole('link', { name: 'Map' })).toBeVisible();
  // every tab is built: none is greyed text
  await expect(tabs.locator('span[title="Not built yet"]')).toHaveCount(0);
});

test('the items tab is the default and an unknown tab falls back to it', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#tabs a.on')).toHaveText(/^Items/);
  await page.goto('/#/nowhere');
  await expect(page.locator('#tabs a.on')).toHaveText(/^Items/);
  await expect(page.locator('#rows tbody tr')).toHaveCount(5);
});

test('each tab is reached from the tab bar', async ({ page }) => {
  await page.goto('/');
  for (const [label, hash] of [['Monsters', '#/monsters'], ['Rooms', '#/rooms'], ['Classes', '#/classes'],
    ['Races', '#/races'], ['Spells', '#/spells'], ['Shops', '#/shops'], ['Characters', '#/characters'], ['Help', '#/help'], ['Packs', '#/packs'], ['Items', '#/items']]) {
    await page.locator('#tabs a', { hasText: label }).click();
    await expect(page).toHaveURL(new RegExp(`${hash}$`));
    await expect(page.locator('#tabs a.on')).toContainText(label);
  }
});

test('the browser back button walks back through the routes', async ({ page }) => {
  await page.goto('/#/items');
  await page.locator('#rows tr', { hasText: 'longsword' }).click();
  await expect(page.locator('#detail h1')).toHaveText('longsword');
  await page.locator('#tabs a', { hasText: 'Monsters' }).click();
  await expect(page.locator('#rows tbody tr')).toHaveCount(2);
  await page.goBack();
  await expect(page.locator('#detail h1')).toHaveText('longsword');
});

test.describe('the jump box', () => {
  test('"/" focuses it, Enter opens the first match', async ({ page }) => {
    await page.goto('/#/monsters');
    await expect(page.locator('#rows tbody tr')).toHaveCount(2);
    await page.keyboard.press('/');
    await expect(page.locator('#jump')).toBeFocused();
    await page.keyboard.type('longs');
    await expect(page.locator('#jump-results li').first()).toContainText('longsword');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/#\/items\/64$/);
    await expect(page.locator('#detail h1')).toHaveText('longsword');
    await expect(page.locator('#jump')).toHaveValue('');
  });

  test('arrows move through the matches', async ({ page }) => {
    await page.goto('/');
    await page.locator('#jump').fill('m');
    const results = page.locator('#jump-results li');
    await expect(results.nth(1)).toBeVisible();
    await expect(results.nth(0)).toHaveClass('on');
    await page.locator('#jump').press('ArrowDown');
    await expect(results.nth(1)).toHaveClass('on');
    await page.locator('#jump').press('ArrowUp');
    await expect(results.nth(0)).toHaveClass('on');
    await page.locator('#jump').press('Escape');
    await expect(page.locator('#jump-results')).toBeHidden();
  });

  test('map/room opens a room, and shops are found by name', async ({ page }) => {
    await page.goto('/');
    await page.locator('#jump').fill('1/4');
    await page.locator('#jump-results li', { hasText: 'Guard Post' }).click();
    await expect(page).toHaveURL(/#\/rooms\/1\/4$/);
    await expect(page.locator('#detail h1')).toHaveText('Guard Post');
    await page.locator('#jump').fill('sword shop');
    await page.locator('#jump-results li', { hasText: 'Sword Shop' }).click();
    await expect(page).toHaveURL(/#\/shops\/5$/);
    await expect(page.locator('#detail h1')).toHaveText('Sword Shop');
  });
});

test('Reload reads the world again and keeps the page', async ({ page }) => {
  await page.goto('/#/items/64');
  await expect(page.locator('#detail h1')).toHaveText('longsword');
  const before = await page.locator('#loaded').textContent();
  await page.waitForTimeout(1100); // the time shown has whole seconds
  await page.locator('#reload').click();
  await expect(page.locator('#reload')).toHaveText('Reload');
  await expect(page.locator('#loaded')).not.toHaveText(before!);
  await expect(page.locator('#detail h1')).toHaveText('longsword');
});
