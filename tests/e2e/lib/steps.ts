import type { BrowserPage } from './cdp.ts';

/** Opens the steps of a drawn turn, the last one unless `at` counts another: they wait behind "Worked for…" until somebody asks. */
export async function openSteps(page: BrowserPage, at = -1): Promise<void> {
  const line = `[...document.querySelectorAll('[data-testid="turn-steps"]')].at(${at})`;
  await page.waitFor(line);
  await page.evaluate(`void (${line}.getAttribute('aria-expanded') === 'false' && ${line}.click())`);
  await page.waitFor(`${line}?.getAttribute('aria-expanded') === 'true'`);
}
