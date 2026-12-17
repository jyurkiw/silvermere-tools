// The Map tab: picking rooms, the round trip to the Rooms tab, the hover card, the context
// menu and ctrl-click to other maps, shop links and the colour switches.
import { test, expect, openMap, roomPoint, roomColour } from './fixtures';

test('the map lays the floor out north up and picks a clicked room', async ({ page }) => {
  await openMap(page, '1/1');
  await expect(page.locator('#maptools .count')).toContainText('5 rooms on this floor');
  await expect(page.locator('#mappick')).toHaveValue('1');
  const shop = await roomPoint(page, '1/1');
  const camp = await roomPoint(page, '1/2');
  const post = await roomPoint(page, '1/4');
  expect(camp.y).toBeLessThan(shop.y); // north is up
  expect(Math.abs(camp.x - shop.x)).toBeLessThan(2);
  expect(post.x).toBeGreaterThan(shop.x); // east is right

  await page.mouse.click(camp.x, camp.y);
  await expect(page).toHaveURL(/#\/map\/1\/2$/);
  await expect(page.locator('#mappanel h1')).toHaveText('Mercenary Camp');
  await expect(page.locator('#mappanel')).toContainText('lair');
  await expect(page.locator('#mappanel .legend')).toBeVisible();
});

test('a room opened in the Rooms tab, and the Map tab back where it was', async ({ page }) => {
  await openMap(page, '1/4');
  await page.locator('#mappanel').getByRole('link', { name: 'Open in Rooms tab' }).click();
  await expect(page).toHaveURL(/#\/rooms\/1\/4$/);
  await expect(page.locator('#detail h1')).toHaveText('Guard Post');
  await page.locator('#tabs a', { hasText: 'Map' }).click();
  await expect(page).toHaveURL(/#\/map\/1\/4$/);
  await expect(page.locator('#mappanel h1')).toHaveText('Guard Post');
});

test("the panel's exits move the map, up and down to the other floor", async ({ page }) => {
  await openMap(page, '1/4');
  await page.locator('#mappanel').getByRole('link', { name: 'Watchtower' }).click();
  await expect(page).toHaveURL(/#\/map\/2\/1$/);
  await expect(page.locator('#maptools .count')).toContainText('1 rooms on this floor');
  await expect(page.locator('#mappick')).toHaveValue('2');
  await page.locator('#mappanel').getByRole('link', { name: 'Guard Post' }).click();
  await expect(page.locator('#mappanel h1')).toHaveText('Guard Post');
});

test('the map picker opens another map', async ({ page }) => {
  await openMap(page, '1/1');
  await page.locator('#mappick').selectOption('2');
  await expect(page).toHaveURL(/#\/map\/2\/1$/);
  await expect(page.locator('#mappanel h1')).toHaveText('Watchtower');
});

test('the map tab with no room picked asks for one', async ({ page }) => {
  await page.goto('/#/map');
  await expect(page.locator('#mappanel')).toContainText('Pick a map above');
});

test.describe('the hover card', () => {
  test('shows what guards the exits and what the room makes', async ({ page }) => {
    await openMap(page, '1/1');
    const post = await roomPoint(page, '1/4');
    await page.mouse.move(post.x, post.y);
    const card = page.locator('#maphover');
    await expect(card).toBeVisible();
    await expect(card.locator('h3')).toHaveText('Guard Post');
    await expect(card).toContainText('Map 1 · Room 4');
    await expect(card.locator('h4')).toHaveText(['Hidden exits', 'Doors and locks', 'Traps', 'Monsters it makes']);
    await expect(card).toContainText('Picklocks − 20');
    await expect(card).toContainText('Springs for 15–30 damage');
    await expect(card).toContainText('locked');
    // off the room and off the card it goes
    await page.mouse.move(5, 5);
    await expect(card).toBeHidden();
  });

  test('its monster links open the Monsters tab', async ({ page }) => {
    await openMap(page, '1/1');
    const camp = await roomPoint(page, '1/2');
    await page.mouse.move(camp.x, camp.y);
    const card = page.locator('#maphover');
    await expect(card).toContainText('A lair');
    await card.getByRole('link', { name: 'mercenary' }).click();
    await expect(page).toHaveURL(/#\/monsters\/20$/);
    await expect(page.locator('#maphover')).toBeHidden();
  });

  test('a plain room says it has nothing', async ({ page }) => {
    await openMap(page, '1/1');
    const lane = await roomPoint(page, '1/3');
    await page.mouse.move(lane.x, lane.y);
    await expect(page.locator('#maphover')).toContainText('Nothing hidden, locked or trapped');
  });
});

test.describe('leaving the map by an exit', () => {
  test('the context menu lists the way off and takes it', async ({ page }) => {
    await openMap(page, '1/1');
    const post = await roomPoint(page, '1/4');
    await page.mouse.click(post.x, post.y, { button: 'right' });
    const menu = page.locator('#mapmenu');
    await expect(menu).toBeVisible();
    await expect(menu.locator('.head')).toHaveText('Guard Post · 1/4');
    await expect(menu.getByRole('menuitem')).toHaveText([/Go up: Watchtower/, 'Pick this room', 'Open in Rooms tab']);
    await menu.getByRole('menuitem', { name: /Go up/ }).click();
    await expect(menu).toBeHidden();
    await expect(page).toHaveURL(/#\/map\/2\/1$/);
    await expect(page.locator('#mappanel h1')).toHaveText('Watchtower');
  });

  test('Escape and a click elsewhere close the menu', async ({ page }) => {
    await openMap(page, '1/1');
    const post = await roomPoint(page, '1/4');
    const menu = page.locator('#mapmenu');
    await page.mouse.click(post.x, post.y, { button: 'right' });
    await expect(menu).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(menu).toBeHidden();
    await page.mouse.click(post.x, post.y, { button: 'right' });
    await expect(menu).toBeVisible();
    await page.locator('#mappanel h1').click();
    await expect(menu).toBeHidden();
  });

  test('the menu picks a room and opens it in the Rooms tab', async ({ page }) => {
    await openMap(page, '1/1');
    const lane = await roomPoint(page, '1/3');
    const menu = page.locator('#mapmenu');
    await page.mouse.click(lane.x, lane.y, { button: 'right' });
    await expect(menu.getByRole('button', { name: 'No exits off this map' })).toBeDisabled();
    await menu.getByRole('menuitem', { name: 'Pick this room' }).click();
    await expect(page).toHaveURL(/#\/map\/1\/3$/);
    await page.mouse.click(lane.x, lane.y, { button: 'right' });
    await menu.getByRole('menuitem', { name: 'Open in Rooms tab' }).click();
    await expect(page).toHaveURL(/#\/rooms\/1\/3$/);
  });

  test('ctrl-click goes straight there when there is one way off', async ({ page }) => {
    await openMap(page, '1/1');
    const post = await roomPoint(page, '1/4');
    await page.mouse.move(post.x, post.y);
    await page.keyboard.down('Control');
    await page.mouse.down();
    await page.mouse.up();
    await page.keyboard.up('Control');
    await expect(page).toHaveURL(/#\/map\/2\/1$/);
    await expect(page.locator('#mapmenu')).toBeHidden();
    // and back down
    const tower = await roomPoint(page, '2/1');
    await page.mouse.move(tower.x, tower.y);
    await page.keyboard.down('Control');
    await page.mouse.down();
    await page.mouse.up();
    await page.keyboard.up('Control');
    await expect(page).toHaveURL(/#\/map\/1\/4$/);
  });
});

test.describe('shops on the map', () => {
  test('the panel links the shop', async ({ page }) => {
    await openMap(page, '1/1');
    const panel = page.locator('#mappanel');
    await expect(panel).toContainText('Shop: Sword Shop');
    await panel.getByRole('link', { name: 'Open shop' }).click();
    await expect(page).toHaveURL(/#\/shops\/5$/);
    await expect(page.locator('#detail h1')).toHaveText('Sword Shop');
  });

  test('the hover card and the menu link the shop', async ({ page }) => {
    await openMap(page, '1/4');
    const shop = await roomPoint(page, '1/1');
    await page.mouse.move(shop.x, shop.y);
    const card = page.locator('#maphover');
    await expect(card.locator('h4').first()).toHaveText('Shop');
    await expect(card.getByRole('link', { name: 'Sword Shop' })).toBeVisible();
    await page.mouse.click(shop.x, shop.y, { button: 'right' });
    await page.locator('#mapmenu').getByRole('menuitem', { name: 'Open shop' }).click();
    await expect(page).toHaveURL(/#\/shops\/5$/);
  });

  test("rooms that aren't shops have no shop link", async ({ page }) => {
    await openMap(page, '1/3');
    await expect(page.locator('#mappanel').getByRole('link', { name: 'Open shop' })).toHaveCount(0);
    const lane = await roomPoint(page, '1/3');
    await page.mouse.click(lane.x, lane.y, { button: 'right' });
    await expect(page.locator('#mapmenu').getByRole('menuitem', { name: 'Open shop' })).toHaveCount(0);
  });
});

test('the Shops and Lairs boxes switch their colours on and off', async ({ page }) => {
  // pick the lane, so neither the shop nor the camp is drawn as picked
  await openMap(page, '1/3');
  const grey = (c: number[]) => Math.max(...c) - Math.min(...c) < 8;
  expect(grey(await roomColour(page, '1/1'))).toBe(false); // shop blue
  expect(grey(await roomColour(page, '1/2'))).toBe(false); // lair purple
  await page.locator('[data-show=shop]').uncheck();
  expect(grey(await roomColour(page, '1/1'))).toBe(true);
  expect(grey(await roomColour(page, '1/2'))).toBe(false);
  await page.locator('[data-show=lair]').uncheck();
  expect(grey(await roomColour(page, '1/2'))).toBe(true);
  await page.locator('[data-show=shop]').check();
  expect(grey(await roomColour(page, '1/1'))).toBe(false);
});

test('the wheel zooms and a drag pans without picking', async ({ page }) => {
  await openMap(page, '1/1');
  const before = await roomPoint(page, '1/4');
  const shop = await roomPoint(page, '1/1');
  await page.mouse.move(shop.x, shop.y);
  await page.mouse.wheel(0, -400);
  const zoomed = await roomPoint(page, '1/4');
  expect(zoomed.x - shop.x).toBeGreaterThan(before.x - shop.x); // further apart
  // a drag from an empty spot moves the map and picks nothing
  const box = (await page.locator('#map').boundingBox())!;
  await page.mouse.move(box.x + 20, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 120, box.y + 70, { steps: 5 });
  await page.mouse.up();
  const panned = await roomPoint(page, '1/4');
  expect(Math.round(panned.x - zoomed.x)).toBe(100);
  await expect(page).toHaveURL(/#\/map\/1\/1$/);
});
