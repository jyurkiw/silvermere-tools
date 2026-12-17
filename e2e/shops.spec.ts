// The Shops tab: by zone and type, what a shop sells and buys, links to rooms and the map.
import { test, expect } from './fixtures';

const rows = (page) => page.locator('#rows tbody tr');

test('the list leaves gang shops out and filters by zone, type and name', async ({ page }) => {
  await page.goto('/#/shops');
  await expect(rows(page)).toHaveCount(2);
  await expect(rows(page).filter({ hasText: 'Gang Stall' })).toHaveCount(0);
  const swords = rows(page).filter({ hasText: 'Sword Shop' });
  await expect(swords).toContainText("Helfgrim's Blades");
  await expect(swords).toContainText('100%');

  // zones are maps, named by their commonest room name
  await expect(page.locator('[data-f=map] option')).toHaveCount(3);
  await page.locator('[data-f=map]').selectOption('1');
  await expect(page).toHaveURL(/map=1/);
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('Sword Shop');
  await page.locator('[data-f=map]').selectOption('2');
  await expect(page.locator('#rows')).toContainText('Nothing matches');
  await page.locator('[data-f=map]').selectOption('');

  await page.locator('[data-f=type]').selectOption({ label: 'Training' });
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('Mage Training Room');
  await expect(page.locator('[data-f=type] option', { hasText: 'Gang Shop' })).toHaveCount(0);
  await page.locator('[data-f=type]').selectOption('');
  await page.locator('[data-f=q]').fill('sword');
  await expect(rows(page)).toHaveCount(1);
});

test("a shop's page: what it sells, what it buys, and the buy-only items", async ({ page }) => {
  await page.goto('/#/shops');
  await rows(page).filter({ hasText: 'Sword Shop' }).click();
  await expect(page).toHaveURL(/#\/shops\/5$/);
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('Sword Shop');
  await expect(d.locator('.sub')).toContainText('100% markup');

  const sells = d.locator('.card', { hasText: 'Sells (1)' });
  const sword = sells.locator('tr', { hasText: 'longsword' });
  await expect(sword).toContainText('24.00g');
  await expect(sword).toContainText('29 / 32');
  await expect(sword).toContainText('every 240 minutes: 99% chance of +2');
  await expect(sells.locator('tr', { hasText: 'dagger' })).toHaveCount(0);

  const buys = d.locator('.card', { hasText: 'Buys (2)' });
  await expect(buys).toContainText('1 of these it never sells');
  await expect(buys.locator('tr', { hasText: 'dagger' }).locator('.chip')).toHaveText('buys only');
  await expect(buys.locator('tr', { hasText: 'longsword' }).locator('.chip')).toHaveCount(0);

  await buys.getByRole('link', { name: 'dagger' }).click();
  await expect(page).toHaveURL(/#\/items\/70$/);
});

test("a shop's rooms link to the Rooms tab and the map", async ({ page }) => {
  await page.goto('/#/shops/5');
  const where = page.locator('#detail .card', { hasText: 'Where' });
  await where.getByRole('link', { name: 'Map' }).click();
  await expect(page).toHaveURL(/#\/map\/1\/1$/);
  await expect(page.locator('#mappanel h1')).toHaveText("Helfgrim's Blades");
  await page.goBack();
  await where.getByRole('link', { name: "Helfgrim's Blades" }).click();
  await expect(page).toHaveURL(/#\/rooms\/1\/1$/);
});

test('a trainer and a gang shop', async ({ page }) => {
  await page.goto('/#/shops/6');
  const trains = page.locator('#detail .card', { hasText: 'Trains' });
  await expect(trains).toContainText('1–10');
  await expect(trains.getByRole('link', { name: 'Mage' })).toBeVisible();
  await expect(page.locator('#detail .card', { hasText: 'Where' })).toContainText('No room has this shop');
  await page.goto('/#/shops/9');
  await expect(page.locator('#detail h1')).toHaveText('Gang Stall');
  await expect(page.locator('#detail')).toContainText('A gang shop');
});
