// The Items tab: list, filters, sorting and an item's page with its links.
import { test, expect, allowErrors } from './fixtures';

const rows = (page) => page.locator('#rows tbody tr');

test('the list filters by name, type, weapon type and limited', async ({ page }) => {
  await page.goto('/#/items');
  await expect(rows(page)).toHaveCount(5);
  await expect(page.locator('#count')).toHaveText('5 entries');

  await page.locator('[data-f=q]').fill('dag');
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('dagger');
  await expect(page).toHaveURL(/q=dag/);
  await page.locator('[data-f=q]').fill('');
  await expect(rows(page)).toHaveCount(5);

  // a weapon type: the worn filter gives way to the weapon type filter
  await page.locator('[data-f=type]').selectOption({ label: 'Weapon' });
  await expect(rows(page)).toHaveCount(2);
  await expect(page.locator('[data-f=worn]')).toHaveCount(0);
  await page.locator('[data-f=wpn]').selectOption({ label: '1-Handed Sharp' });
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('longsword');
  await page.locator('[data-f=type]').selectOption({ label: 'Any type' });
  await expect(page).not.toHaveURL(/wpn=/);

  await page.locator('[data-f=limited]').check();
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('opal ring');
});

test('the list sorts by a column, both ways', async ({ page }) => {
  await page.goto('/#/items');
  await expect(rows(page)).toHaveCount(5);
  const names = () => page.locator('#rows tbody tr td:nth-child(2)').allTextContents();
  await page.locator('th[data-k=name]').click();
  expect(await names()).toEqual(['dagger', 'iron key', 'leather armour', 'longsword', 'opal ring']);
  await page.locator('th[data-k=name]').click();
  expect(await names()).toEqual(['opal ring', 'longsword', 'leather armour', 'iron key', 'dagger']);
});

test("an item's page: stats, where to get it, and links onward", async ({ page }) => {
  await page.goto('/#/items');
  await rows(page).filter({ hasText: 'longsword' }).click();
  await expect(page).toHaveURL(/#\/items\/64$/);
  await expect(rows(page).filter({ hasText: 'longsword' })).toHaveClass(/sel/);
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('longsword');
  await expect(d.locator('.card', { hasText: 'Stats' })).toContainText('3–12');
  const where = d.locator('.card', { hasText: 'Where to get it' });
  await expect(where).toContainText('24.00g');
  await expect(where).toContainText('29 / 32');
  await expect(where.getByRole('link', { name: "Helfgrim's Blades" })).toBeVisible();
  await expect(where).toContainText('50%');
  // the raw record folds open
  await d.locator('details.raw summary').click();
  await expect(d.locator('details.raw pre')).toContainText('"name": "longsword"');

  await where.getByRole('link', { name: 'mercenary' }).click();
  await expect(page).toHaveURL(/#\/monsters\/20$/);
  await page.goBack();
  await where.getByRole('link', { name: 'Sword Shop' }).click();
  await expect(page).toHaveURL(/#\/shops\/5$/);
  await expect(page.locator('#detail h1')).toHaveText('Sword Shop');
});

test('a limited item shows its copies', async ({ page }) => {
  await page.goto('/#/items?limited=1');
  await rows(page).first().click();
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('opal ring');
  await expect(d.locator('.card', { hasText: 'Limited' })).toContainText('Copies allowed');
  await expect(d.locator('.card', { hasText: 'Where to get it' })).toContainText('No shop, monster or room has it');
});

test('on a narrow screen the list and the page take turns, and Back keeps the filter', async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 900 });
  await page.goto('/#/items?limited=1');
  await expect(page.locator('#detail')).toBeHidden();
  await rows(page).first().click();
  await expect(page.locator('#list')).toBeHidden();
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('opal ring');
  await d.getByRole('link', { name: '← Back to the list' }).click();
  await expect(page).toHaveURL(/#\/items\?limited=1$/);
  await expect(page.locator('#list')).toBeVisible();
  await expect(d).toBeHidden();
});

test('a missing item is an error, not a crash', async ({ page }) => {
  allowErrors(page, /404/);
  await page.goto('/#/items/9999');
  await expect(page.locator('#detail .error')).toContainText('no item 9999');
});
