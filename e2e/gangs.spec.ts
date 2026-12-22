// The Gangs tab: the list, a gang's members and flags, links to character pages.
import { test, expect } from './fixtures';

const rows = (page) => page.locator('#rows tbody tr');

test('the list shows name, leader, members, experience and founding date', async ({ page }) => {
  await page.goto('/#/gangs');
  await expect(rows(page)).toHaveCount(2);
  const wolves = rows(page).filter({ hasText: 'Iron Wolves' });
  await expect(wolves).toContainText('Bram');
  await expect(wolves).toContainText('125,000');
  await expect(wolves).toContainText('2024-03-09');
  // a leader with no character is plain text; flags are words
  const ghosts = rows(page).filter({ hasText: 'Lost Ghosts' });
  await expect(ghosts.locator('a')).toHaveCount(0);
  await expect(ghosts).toContainText('disbanded');
  await expect(ghosts).toContainText('hidden from the top gangs list');
  await page.locator('[data-f=q]').fill('bram');
  await expect(rows(page)).toHaveCount(1);
  await expect(page).toHaveURL(/q=bram/);
});

test("a gang's page lists its members, linked to their characters", async ({ page }) => {
  await page.goto('/#/gangs');
  await rows(page).filter({ hasText: 'Iron Wolves' }).click();
  await expect(page).toHaveURL(/#\/gangs\/\d+$/);
  const d = page.locator('#detail');
  await expect(d.locator('h1')).toHaveText('Iron Wolves');
  await expect(d.locator('.sub')).toContainText('founded 2024-03-09');
  const members = d.locator('.card', { hasText: 'Members (2)' });
  await expect(members.locator('tr', { hasText: 'Bram Ironside' })).toContainText('leader');
  await expect(members.locator('tr', { hasText: 'Wren Ashby' })).toContainText('Mage');
  await expect(members.getByRole('link', { name: 'Wren Ashby' })).toHaveAttribute('href', /#\/characters\/\d+$/);
  await expect(d.locator('.card', { hasText: 'Gang house' })).toContainText('holds no gang house');
  await expect(d.locator('.card', { hasText: 'Flags' })).toContainText('none');
});

test('a disbanded gang shows its flags and no members', async ({ page }) => {
  await page.goto('/#/gangs');
  await rows(page).filter({ hasText: 'Lost Ghosts' }).click();
  const d = page.locator('#detail');
  await expect(d.locator('.card', { hasText: 'Flags' }).locator('.chip')).toHaveText(['disbanded', 'hidden from the top gangs list']);
  await expect(d).toContainText('No character is in this gang');
});
