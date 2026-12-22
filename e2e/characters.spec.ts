// The Characters tab: the list and its filters, and a character's page with its links.
import { test, expect } from './fixtures';

const rows = (page) => page.locator('#rows tbody tr');

test('the list shows who they are and where, and filters by name, class and race', async ({ page }) => {
  await page.goto('/#/characters');
  // Tess, and the two Iron Wolves the gangs seed adds
  await expect(rows(page)).toHaveCount(3);
  const tess = rows(page).filter({ hasText: 'Tess Quill' });
  await expect(tess).toContainText('Tess Quill');
  await expect(tess).toContainText('Elf');
  await expect(tess).toContainText('Mage');
  await expect(tess).toContainText("Helfgrim's Blades");
  await expect(tess).toContainText('5,000');
  await expect(tess).toContainText('Night Owls');
  await expect(tess).not.toContainText('never');

  await page.locator('[data-f=q]').fill('zzz');
  await expect(page.locator('#rows')).toContainText('Nothing matches');
  await page.locator('[data-f=q]').fill('tess');
  await expect(rows(page)).toHaveCount(1);
  await page.locator('[data-f=class]').selectOption({ label: 'Mage' });
  await expect(rows(page)).toHaveCount(1);
  await page.locator('[data-f=race]').selectOption({ label: 'Elf' });
  await expect(page).toHaveURL(/race=1/);
  await expect(rows(page)).toHaveCount(1);
});

test("a character's page: sheet, progress, money, social and place", async ({ page }) => {
  await page.goto('/#/characters');
  await rows(page).first().click();
  await expect(page).toHaveURL(/#\/characters\/\d+/);
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('Tess Quill');
  await expect(d.locator('.sub')).toContainText('level 3');
  await expect(d.locator('.sub').getByRole('link', { name: 'Mage' })).toBeVisible();

  const sheet = d.locator('.card', { hasText: 'Sheet' }).first();
  await expect(sheet).toContainText('18 / 24');
  await expect(sheet).toContainText('Mana');
  await expect(sheet.locator('tr', { hasText: 'Strength' })).toContainText('42');
  await expect(d.locator('.card', { hasText: 'Skills' }).locator('tr', { hasText: 'Perception' })).toContainText('15');

  const progress = d.locator('.card', { hasText: 'Progress' });
  await expect(progress).toContainText('5,000');
  await expect(progress).toContainText('1d 1h 0m');
  await expect(progress).toContainText('Last death');

  await expect(d.locator('.card', { hasText: 'Money' })).toContainText('3.00g');

  const social = d.locator('.card', { hasText: 'Social' });
  await expect(social).toContainText('shoulder-length red hair');
  await expect(social).toContainText('sea-blue eyes');
  await expect(social).toContainText('Seedy');
  // a gang with no record shows its name, unlinked
  await expect(social).toContainText('Night Owls');
  await expect(social).toContainText('no such gang');
});

test('worn, carried and key items, spells and rooms are links', async ({ page }) => {
  await page.goto('/#/characters/1');
  const d = page.locator('#detail');
  const gear = d.locator('.card', { hasText: 'Equipment' });
  await expect(gear.locator('tr', { hasText: 'Torso' })).toContainText('leather armour');
  await expect(gear).toContainText('Wielding');
  await expect(d.locator('.card', { hasText: 'Inventory (1)' }).getByRole('link', { name: 'dagger' })).toBeVisible();
  await expect(d.locator('.card', { hasText: 'Key ring (1)' }).getByRole('link', { name: 'iron key' })).toBeVisible();
  await expect(d.locator('.card', { hasText: 'Spells in effect' })).toContainText('magic missile');
  await expect(d.locator('.card', { hasText: 'Spellbook (1)' }).getByRole('link', { name: 'magic missile' })).toBeVisible();

  await gear.getByRole('link', { name: 'leather armour' }).click();
  await expect(page).toHaveURL(/#\/items\/65$/);
  await page.goBack();
  await d.locator('.sub').getByRole('link', { name: 'Elf' }).click();
  await expect(page).toHaveURL(/#\/races\/1$/);
  await page.goBack();

  const where = d.locator('.card', { hasText: 'Location' });
  await expect(where).toContainText('Recent rooms');
  await where.getByRole('link', { name: 'Mercenary Camp' }).click();
  await expect(page).toHaveURL(/#\/rooms\/1\/2$/);
});

test('colour codes in the title and description are drawn as colours', async ({ page }) => {
  await page.goto('/#/characters/1');
  const d = page.locator('#detail');
  const title = d.locator('.term span', { hasText: 'The Red' });
  await expect(title).toHaveClass(/f1b/);
  const desc = d.locator('.card', { hasText: 'Description' });
  await expect(desc.locator('.term span', { hasText: 'green-cloaked' })).toHaveClass(/f2/);
  await expect(desc).not.toContainText('[32m');
  await expect(desc).toContainText('Approved by a sysop');
  // the raw record never holds the suicide password's column
  await d.locator('details.raw summary').click();
  await expect(d.locator('details.raw pre')).not.toContainText('suicpw');
});

test('the jump box finds a character', async ({ page }) => {
  await page.goto('/');
  await page.keyboard.press('/');
  await page.locator('#jump').fill('tess');
  await page.locator('#jump-results li', { hasText: 'Tess Quill' }).click();
  await expect(page).toHaveURL(/#\/characters\/1$/);
});
