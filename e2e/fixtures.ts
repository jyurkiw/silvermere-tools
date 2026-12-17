// Shared by the specs: a `page` that fails the test on any page error or console error,
// and helpers for the map's canvas.
import { test as base, expect, type Page } from '@playwright/test';

// The page's own globals (app.js), for page.evaluate.
declare const MAP: any;
declare function screenOf(x: number, y: number): [number, number];

const allowed = new WeakMap<Page, RegExp[]>();

/** Lets console errors matching `re` through, for a test that asks for a 404 on purpose. */
export function allowErrors(page: Page, re: RegExp) {
  allowed.set(page, [...(allowed.get(page) ?? []), re]);
}

export const test = base.extend({
  page: async ({ page }, use) => {
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(`page error: ${e.message}`));
    page.on('console', (m) => {
      // a failed load is reported with its address below
      if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(`console: ${m.text()}`);
    });
    page.on('response', (r) => {
      if (r.status() >= 400) errors.push(`HTTP ${r.status()}: ${new URL(r.url()).pathname}`);
    });
    await use(page);
    const ok = allowed.get(page) ?? [];
    expect(errors.filter((e) => !ok.some((re) => re.test(e)))).toEqual([]);
  },
});

export { expect };

/** Opens the map on room `key` ("1/4") and waits for it to be laid out and picked. */
export async function openMap(page: Page, key: string) {
  await page.goto(`/#/map/${key}`);
  await expect(page.locator('#maptools .count')).toContainText('rooms on this floor');
  await expect(page.locator('#mappanel .sub')).toContainText(`room ${key.split('/')[1]}`);
}

/** Where room `key` of the layout shown is, in page coordinates. */
export async function roomPoint(page: Page, key: string): Promise<{ x: number; y: number }> {
  // let a smooth centring finish
  await page.waitForTimeout(400);
  return page.evaluate((key) => {
    const r = MAP.byKey.get(key);
    if (!r) throw new Error(`room ${key} isn't on the map shown`);
    const box = document.getElementById('map')!.getBoundingClientRect();
    const [x, y] = screenOf(r.x, r.y);
    return { x: box.left + x, y: box.top + y };
  }, key);
}

/** The colour drawn at the middle of room `key`: [r, g, b]. */
export async function roomColour(page: Page, key: string): Promise<number[]> {
  await page.waitForTimeout(400);
  return page.evaluate((key) => {
    const r = MAP.byKey.get(key);
    const [x, y] = screenOf(r.x, r.y);
    const ctx = (document.getElementById('map') as HTMLCanvasElement).getContext('2d')!;
    return [...ctx.getImageData(Math.round(x * MAP.dpr), Math.round(y * MAP.dpr), 1, 1).data.slice(0, 3)];
  }, key);
}
