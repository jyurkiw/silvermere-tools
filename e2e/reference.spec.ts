// The Monsters, Classes, Races and Spells tabs.
import { test, expect } from './fixtures';

const rows = (page) => page.locator('#rows tbody tr');

test.describe('monsters', () => {
  test('the list filters lairs and orphans', async ({ page }) => {
    await page.goto('/#/monsters');
    await expect(rows(page)).toHaveCount(2);
    await page.locator('[data-f=lair]').check();
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page).first()).toContainText('mercenary');
    await page.locator('[data-f=lair]').uncheck();
    await page.locator('[data-f=orphan]').check();
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page).first()).toContainText('lost ghost');
  });

  test("a monster's page: experience, loot and its lair", async ({ page }) => {
    await page.goto('/#/monsters/20');
    const d = page.locator('#detail');
    await expect(d.locator('h1')).toHaveText('mercenary');
    await expect(d.locator('.sub')).toContainText('150 XP');
    await expect(d.locator('.card', { hasText: 'Loot' })).toContainText('longsword 50%');
    await d.locator('.card', { hasText: 'Where' }).getByRole('link', { name: 'Mercenary Camp' }).click();
    await expect(page).toHaveURL(/#\/rooms\/1\/2$/);
    await expect(page.locator('#detail h1')).toHaveText('Mercenary Camp');
  });

  test('an orphan says so', async ({ page }) => {
    await page.goto('/#/monsters/21');
    await expect(page.locator('#detail .sub')).toContainText('orphaned');
    await expect(page.locator('#detail')).toContainText('Orphaned: no room spawns it');
  });
});

test.describe('classes and races', () => {
  test("a class's page: its spells and trainer", async ({ page }) => {
    await page.goto('/#/classes');
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().click();
    const d = page.locator('#detail');
    await expect(d.locator('h1')).toHaveText('Mage');
    await expect(d.locator('.card', { hasText: 'Spells it can cast' }).getByRole('link', { name: 'magic missile' })).toBeVisible();
    await d.locator('.card', { hasText: 'Trained at' }).getByRole('link', { name: 'Mage Training Room' }).click();
    await expect(page).toHaveURL(/#\/shops\/6$/);
  });

  test("a class's experience by level, for the race chosen", async ({ page }) => {
    await page.goto('/#/classes/1');
    const c = page.locator('#detail .card', { hasText: 'Experience by level' });
    const race = c.getByLabel('Race');
    await expect(race.locator('option')).toHaveText(['Pick a race…', 'Elf (+25%)', 'Gnome (-10%)']);
    await expect(c.locator('table')).toHaveCount(0);
    // Mage +40 and Elf +25: the +65 the engine's tests work out by hand
    await race.selectOption({ label: 'Elf (+25%)' });
    await expect(c.locator('.note')).toHaveText('+65% together: Mage +40%, Elf +25%');
    const levels = c.locator('tr:has(td)');
    await expect(levels).toHaveCount(50);
    await expect(levels.nth(0).locator('td')).toHaveText(['1', '0', '0']);
    await expect(levels.nth(2).locator('td')).toHaveText(['3', '3,300', '1,650']);
    await expect(levels.nth(49).locator('td')).toHaveText(['50', '445,812,100', '58,149,400']);
    await race.selectOption({ label: 'Gnome (-10%)' });
    await expect(c.locator('.note')).toHaveText('+30% together: Mage +40%, Gnome -10%');
    await expect(levels.nth(1).locator('td')).toHaveText(['2', '1,300', '1,300']);
    // the race stays chosen on the way back to a class
    await page.goto('/#/races/1');
    await expect(page.locator('#detail h1')).toHaveText('Elf');
    await page.goto('/#/classes/1');
    await expect(race).toHaveValue('2');
    await expect(levels).toHaveCount(50);
    await race.selectOption('');
    await expect(c.locator('table')).toHaveCount(0);
  });

  test('the experience table fits a narrow window', async ({ page }) => {
    await page.setViewportSize({ width: 380, height: 700 });
    await page.goto('/#/classes/1');
    await page.getByLabel('Race').selectOption('1');
    const box = page.locator('.explevels');
    await expect(box.locator('tr:has(td)')).toHaveCount(50);
    expect(await box.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  });

  test("a race's page", async ({ page }) => {
    await page.goto('/#/races');
    await expect(rows(page)).toHaveCount(2);
    await rows(page).first().click();
    await expect(page.locator('#detail h1')).toHaveText('Elf');
    await expect(page.locator('#detail .card', { hasText: 'Stats' })).toContainText('Strength');
    await expect(page.locator('#detail .card', { hasText: 'Race' })).toContainText('Characters');
  });
});

test.describe('spells', () => {
  test('the list filters by school, level and orphans', async ({ page }) => {
    await page.goto('/#/spells');
    await expect(rows(page)).toHaveCount(2);
    await page.locator('[data-f=q]').fill('mmis');
    await expect(rows(page)).toHaveCount(1);
    await page.locator('[data-f=q]').fill('');
    await page.locator('[data-f=lvmin]').fill('2');
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page).first()).toContainText('forgotten word');
    await page.locator('[data-f=lvmin]').fill('');
    await page.locator('[data-f=school]').selectOption('orphan');
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page).first()).toContainText('forgotten word');
  });

  test("a spell's page names who casts it", async ({ page }) => {
    await page.goto('/#/spells/1');
    const d = page.locator('#detail');
    await expect(d.locator('h1')).toHaveText('magic missile');
    await expect(d.locator('.sub')).toContainText('"mmis"');
    await expect(d.getByRole('link', { name: 'Mage' }).first()).toBeVisible();
    await page.goto('/#/spells/2');
    await expect(page.locator('#detail .sub')).toContainText('orphaned');
  });
});
