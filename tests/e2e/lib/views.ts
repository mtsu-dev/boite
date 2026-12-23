import type { BrowserPage } from './cdp.ts';

/**
 * Lists the threads by project or by recency: the View group of the display
 * menu, the sidebar's or, when `prefix` is `mobile-`, the phone's.
 */
export async function showThreadView(page: BrowserPage, view: 'projects' | 'recent', prefix = ''): Promise<void> {
  await openDisplayOptions(page, prefix);
  const row = `[data-testid=${prefix}view-switch] [data-value="view:${view}"]`;
  if (await page.evaluate(`document.querySelector('${row}').getAttribute('aria-checked') !== 'true'`)) await page.click(row);
  await page.waitFor(`document.querySelector('${row}')?.getAttribute('aria-checked') === 'true'`);
  await closeDisplayOptions(page, prefix);
}

/** Orders the projects by recent activity or by the user's own arrangement, from the same panel. */
export async function setProjectOrder(page: BrowserPage, order: 'recent' | 'manual', prefix = ''): Promise<void> {
  const trigger = `[data-testid=${prefix}grouping-options]`, menu = `[data-testid=${prefix}grouping-options-menu]`;
  if (await page.evaluate(`document.querySelector('${trigger}')?.getAttribute('aria-expanded') !== 'true'`)) await page.click(trigger);
  await page.click(`${menu} [data-value="order:${order}"]`);
  await page.waitFor(`document.querySelector('${menu} [data-testid=${prefix}project-sort]')?.dataset.order === '${order}'`);
  await page.click(trigger);
  await page.waitFor(`!document.querySelector('${menu}')`);
}

/**
 * Opens the thread list's display menu, which holds the project and
 * machine filters and Add a project since the redesign. A choice leaves it open.
 */
export async function openDisplayOptions(page: BrowserPage, prefix = ''): Promise<void> {
  const trigger = `[data-testid=${prefix}grouping-options]`;
  await page.waitFor(`document.querySelector('${trigger}')`);
  if (await page.evaluate(`document.querySelector('${trigger}').getAttribute('aria-expanded') !== 'true'`)) await page.click(trigger);
  await page.waitFor(`document.querySelector('[data-testid=${prefix}grouping-options-menu]')`);
}

/** Closes the display menu again when a choice left it open. */
export async function closeDisplayOptions(page: BrowserPage, prefix = ''): Promise<void> {
  const trigger = `[data-testid=${prefix}grouping-options]`;
  if (await page.evaluate(`document.querySelector('${trigger}')?.getAttribute('aria-expanded') === 'true'`)) await page.click(trigger);
  await page.waitFor(`!document.querySelector('[data-testid=${prefix}grouping-options-menu]')`);
}

/** Opens the Recent view's project filter, inside the display menu. */
export async function openProjectFilter(page: BrowserPage, prefix = ''): Promise<void> {
  await openDisplayOptions(page, prefix);
  await page.click(`[data-testid=${prefix}project-filter]`);
  await page.waitFor(`document.querySelector('[data-testid=${prefix}project-filter-menu]')`);
}

/** Add a project, the last row of the sidebar's display menu; a phone has it in its New menu. */
export async function clickAddProject(page: BrowserPage): Promise<void> {
  await openDisplayOptions(page);
  await page.click('[data-testid=grouping-options-menu] [data-testid=add-project]');
}
