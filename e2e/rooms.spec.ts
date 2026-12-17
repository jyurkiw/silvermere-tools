// The Rooms tab: maps, rooms, a room's page with its exits' rules and spawns.
import { test, expect } from './fixtures';

const rows = (page) => page.locator('#rows tbody tr');

test('maps, then the rooms of one, searched by name or number', async ({ page }) => {
  await page.goto('/#/rooms');
  await expect(page.locator('#count')).toHaveText('2 maps');
  await expect(page.locator('#list .note')).toContainText('MudPlay set');
  await page.locator('#rows tr[data-m="1"]').click();
  await expect(page).toHaveURL(/#\/rooms\/1$/);
  await expect(rows(page)).toHaveCount(5);
  await expect(rows(page).filter({ hasText: "Helfgrim's Blades" })).toContainText('shop');
  await expect(rows(page).filter({ hasText: 'Mercenary Camp' })).toContainText('lair');
  await page.locator('[data-f=q]').fill('guard');
  await expect(rows(page)).toHaveCount(1);
  await page.locator('[data-f=q]').fill('5');
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page).first()).toContainText('Trap Hall');
  await page.locator('[data-f=map]').selectOption('2');
  await expect(page).toHaveURL(/#\/rooms\/2$/);
  await expect(rows(page)).toHaveCount(1);
});

test("a room's page: what guards its exits, what it makes, where it leads", async ({ page }) => {
  await page.goto('/#/rooms/1/4');
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('Guard Post');
  await expect(d.locator('.sub')).toHaveText('Map 1, room 4');
  const exits = d.locator('.card', { hasText: 'Exits' });
  await expect(exits).toContainText('Pick the lock: d100 under Picklocks − 20');
  await expect(exits).toContainText('Bash: d100 under Strength − 20');
  await expect(exits).toContainText('Springs for 15–30 damage');
  await expect(exits).toContainText('Search: d100 under Perception − 15');
  const spawns = d.locator('.card', { hasText: 'Monsters it makes' });
  await expect(spawns).toContainText('Now and then');
  await expect(d.locator('.card', { hasText: 'Leads here' })).toContainText('Quiet Lane');

  await exits.getByRole('link', { name: 'Watchtower' }).click();
  await expect(page).toHaveURL(/#\/rooms\/2\/1$/);
  await expect(page.locator('#detail h1')).toHaveText('Watchtower');
  await page.goBack();
  await spawns.getByRole('link', { name: 'mercenary' }).click();
  await expect(page).toHaveURL(/#\/monsters\/20$/);
});

test("a lair's and a shop's page", async ({ page }) => {
  await page.goto('/#/rooms/1/2');
  const lair = page.locator('#detail .card').filter({ has: page.locator('h2', { hasText: /^Lair$/ }) });
  await expect(lair).toContainText('Most at once');
  await expect(lair.getByRole('link', { name: 'mercenary' })).toBeVisible();
  await expect(lair).toContainText('150'); // the set's average experience
  await page.goto('/#/rooms/1/1');
  await page.locator('#detail .card', { hasText: 'Here' }).getByRole('link', { name: 'Sword Shop' }).click();
  await expect(page).toHaveURL(/#\/shops\/5$/);
});

test('Show on map opens the map on the room', async ({ page }) => {
  await page.goto('/#/rooms/1/4');
  await page.getByRole('link', { name: 'Show on map' }).click();
  await expect(page).toHaveURL(/#\/map\/1\/4$/);
  await expect(page.locator('#mapview')).toBeVisible();
  await expect(page.locator('#main')).toBeHidden();
  await expect(page.locator('#mappanel h1')).toHaveText('Guard Post');
});
