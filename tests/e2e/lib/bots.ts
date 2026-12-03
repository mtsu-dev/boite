import type { BrowserPage } from './cdp.ts';
import { mobileAction } from './mobile.ts';

/**
 * The mochis on a desktop: an entry each at the head of the window's sidebar
 * (`SidebarMochis.svelte`), teams first, a row for one at work and a face for
 * one at rest, and the `+` beside the heading that creates either. A phone
 * (720 px and below) lists `agent-entry-<id>` rows on its Mochis screen instead.
 */
export const sidebarBot = (agentId: string) => `[data-testid="sidebar-mochi"][data-agent-id="${agentId}"]`;
export const sidebarTeam = (teamId: string) => `[data-testid="sidebar-mochi"][data-team-id="${teamId}"]`;

/** Opens a bot's conversation on the Mochis page from its entry in the sidebar. */
export async function openSidebarBot(page: BrowserPage, agentId: string, timeoutMs?: number): Promise<void> {
  await page.waitFor(`document.querySelector('${sidebarBot(agentId)}')`, timeoutMs);
  await page.click(sidebarBot(agentId));
  await page.waitFor(`document.querySelector('[data-testid="agents-page"]') && document.querySelector('${sidebarBot(agentId)}')?.getAttribute('aria-current') === 'page'`, timeoutMs);
}

/** Opens a team's chat on the Mochis page from its entry in the sidebar. */
export async function openSidebarTeam(page: BrowserPage, teamId: string, timeoutMs?: number): Promise<void> {
  await page.waitFor(`document.querySelector('${sidebarTeam(teamId)}')`, timeoutMs);
  await page.click(sidebarTeam(teamId));
  await page.waitFor(`document.querySelector('[data-testid="agents-page"]')`, timeoutMs);
}

/** A real right click on `selector`, at its centre: the menu a desktop opens there. */
export async function rightClick(page: BrowserPage, selector: string): Promise<void> {
  await page.waitFor(`document.querySelector('${selector}')?.getBoundingClientRect().width > 0`);
  const at = await page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${selector}').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
  for (const type of ['mousePressed', 'mouseReleased']) await page.send('Input.dispatchMouseEvent', { type, ...at, button: 'right', buttons: type === 'mousePressed' ? 2 : 0, clickCount: 1 });
}

/** The `+` menu for a new bot or team, beside the Mochis heading of a desktop's sidebar. */
export async function mochiAdd(page: BrowserPage, what: 'bot' | 'team'): Promise<void> {
  await page.waitFor(`document.querySelector('[data-testid="sidebar-mochis-add"]')?.getBoundingClientRect().width > 0`);
  await page.click('[data-testid="sidebar-mochis-add"]');
  await page.click(`[data-testid="context-menu"] [data-value="${what}"]`);
  await page.waitFor(`!document.querySelector('[data-testid="context-menu"]')`);
}

/**
 * Opens a bot's conversation the way the screen offers it: its entry in the
 * sidebar on a desktop, the Mochis tab then its row on a phone (720 px and below).
 */
export async function openBot(page: BrowserPage, agentId: string, timeoutMs?: number): Promise<void> {
  if (!await page.evaluate<boolean>(`matchMedia('(max-width: 720px)').matches`)) return openSidebarBot(page, agentId, timeoutMs);
  const row = `[data-testid="agent-entry-${agentId}"]`;
  // A phone opens on a draft, which hides the tab bar: back to the list first.
  if (!await page.evaluate<boolean>(`document.querySelector('${row}')?.getBoundingClientRect().width > 0`)) await mobileAction(page, 'mobile-agents');
  await page.waitFor(`document.querySelector('${row}')?.getBoundingClientRect().width > 0`, timeoutMs);
  await page.click(row);
  await page.waitFor(`document.querySelector('[data-testid="agents-page"]')`, timeoutMs);
}
