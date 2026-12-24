// The edit forms on a character's page (smt serve --edit). They change Bram Ironside, whom
// no other spec's numbers depend on, one test after the other.
import { test, expect, allowErrors } from './fixtures';

test.describe.configure({ mode: 'serial' });

async function bram(page) {
  await page.goto('/#/characters?q=bram');
  await page.locator('#rows tbody tr').first().click();
  const edit = page.getByRole('region', { name: 'Edit' });
  await expect(edit).toBeVisible();
  return edit;
}

test('it warns, and says which database it changes', async ({ page }) => {
  const edit = await bram(page);
  await expect(edit.getByRole('note')).toContainText("You can't make edits to a server that is running.");
  await expect(edit.getByRole('note')).toContainText('world.db');
});

test('money is asked about, saved, and shown', async ({ page }) => {
  const edit = await bram(page);
  await edit.getByLabel('gold').fill('25');
  const bank = edit.locator('[name=bank0]');
  await expect(bank).toHaveValue('700');
  await bank.fill('20000');

  // saying no changes nothing
  page.once('dialog', (d) => d.dismiss());
  await edit.getByRole('button', { name: 'Save the money' }).click();
  await expect(edit.getByRole('status')).toHaveText('');

  let asked = '';
  page.once('dialog', (d) => { asked = d.message(); d.accept(); });
  await edit.getByRole('button', { name: 'Save the money' }).click();
  await expect(edit.getByRole('status')).toHaveText("Bram Ironside's money is saved.");
  expect(asked).toContain('gold: 0 to 25');
  expect(asked).toContain('700 to 20,000 copper');
  const card = page.locator('#detail .card', { hasText: 'Money' });
  await expect(card).toContainText('25.00g');
  await expect(card).toContainText('2.00p');
});

test('an item is looked for, picked and given', async ({ page }) => {
  const edit = await bram(page);
  const give = edit.getByRole('button', { name: 'Give it' });
  await expect(give).toBeDisabled();
  await edit.getByLabel('Item').fill('longsword');
  await edit.locator('.found label').first().click();
  await edit.getByLabel('How many').fill('2');
  await give.click();
  await expect(edit.getByRole('status')).toContainText('Bram Ironside given 2 x longsword');
  await expect(page.locator('#detail .card', { hasText: 'Inventory (2)' })).toContainText('longsword');
});

test('a level is explained, asked about and set', async ({ page }) => {
  const edit = await bram(page);
  const level = edit.getByLabel('Level');
  await expect(level).toHaveValue('7');
  await level.fill('5');
  await expect(edit.locator('[data-means]')).toContainText('resets the stats');
  await level.fill('9');
  await expect(edit.locator('[data-means]')).toContainText('of the 2 levels are added');
  let asked = '';
  page.once('dialog', (d) => { asked = d.message(); d.accept(); });
  await edit.getByRole('button', { name: 'Set the level' }).click();
  await expect(edit.getByRole('status')).toContainText('Bram Ironside is level 9 now.');
  expect(asked).toContain('from level 7 to 9');
  await expect(edit.getByLabel('Level')).toHaveValue('9');
  await expect(page.locator('#rows tbody tr').first()).toContainText('9');
});

// tests/edit.rs has the lock itself; this is what the page does with the refusal
test('a change refused leaves the form as it was typed', async ({ page }) => {
  allowErrors(page, /409/);
  const edit = await bram(page);
  await page.route('**/api/edit/characters/*/money', (r) =>
    r.fulfill({ status: 409, json: { error: 'the server is running, and would write over the change: stop it first' } }));
  await edit.getByLabel('gold').fill('99');
  page.once('dialog', (d) => d.accept());
  await edit.getByRole('button', { name: 'Save the money' }).click();
  await expect(edit.getByRole('status')).toContainText('the server is running');
  await expect(edit.getByLabel('gold')).toHaveValue('99');
  await expect(edit.getByRole('button', { name: 'Save the money' })).toBeEnabled();
});
