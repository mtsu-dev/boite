import type { BrowserPage } from './cdp.ts';

/**
 * The phone's slides and sheets (`app.css`'s `screen-*` and `sheet-*` keyframes) have come
 * to rest: what is measured or tapped next is where it stays.
 */
export const screensSettled = `!document.getAnimations().some(animation => /^(screen|sheet)-/.test(animation.animationName ?? '') && animation.playState === 'running')`;

// A push keeps the outgoing bar mounted under the conversation until the slide ends.
const activeTabs = '[data-testid=mobile-tabs]:not([inert])';
const back = '[data-testid=mobile-back]';
const leaveSettings = '[data-testid=mobile-settings-leave]';

/** From a conversation, which hides the bottom bar, Back leads to the list that shows it. */
export async function toMobileList(page: BrowserPage): Promise<void> {
  // A core can be ready before the phone's navigation chunk mounts after pairing.
  await page.waitFor(`document.querySelector('${activeTabs}, ${back}, ${leaveSettings}')`);
  if (await page.evaluate(`!!document.querySelector('${activeTabs}')`)) return;
  // Settings is a page over the place it was opened from (MobileNavigation.svelte leaveSettings): its arrow leads back
  // there, to the list or to the conversation it covered, whose own arrow then leads to the list.
  if (await page.evaluate(`!!document.querySelector('${leaveSettings}')`)) {
    await page.click(leaveSettings);
    await page.waitFor(`document.querySelector('${activeTabs}, ${back}')`);
    if (await page.evaluate(`!!document.querySelector('${activeTabs}')`)) return;
  }
  await page.click(back);
  await page.waitFor(`document.querySelector('${activeTabs}')`);
}

/** The list header's buttons, beside its places: Settings' gear and Activity's inbox. */
const headerDestinations = new Set(['mobile-settings', 'mobile-activity']);

/** Navigate through the phone's bottom bar, from a conversation too; Settings and Activity are the list header's. */
export async function mobileAction(page: BrowserPage, destination: string): Promise<void> {
  await toMobileList(page);
  await page.click(headerDestinations.has(destination) ? `[data-testid=mobile-header] [data-testid=${destination}]` : `${activeTabs} [data-testid=${destination}]`);
}

/** A new draft from the thread list's "New" in its header, through its menu where it offers a project too. */
export async function newMobileThread(page: BrowserPage): Promise<void> {
  await toMobileList(page);
  await page.click('[data-testid=mobile-new]');
  if (await page.evaluate<boolean>(`document.querySelector('[data-testid=mobile-new]')?.getAttribute('aria-haspopup') === 'menu'`)) {
    await page.click('[data-testid=mobile-new-thread]');
  }
}

/** The panel from the conversation header's Panels door, on a phone too. */
export async function openMobilePanel(page: BrowserPage): Promise<void> {
  await page.click('[data-testid=panel-toggle]');
  await page.waitFor(`document.querySelector('[data-testid=right-panel]')`);
}

/** Limits, once Settings is open: a desktop tab, or on a phone the second tab of the Usage screen. */
export async function openLimitsTab(page: BrowserPage): Promise<void> {
  await page.waitFor(`document.querySelector('[data-testid=mobile-settings-home], [data-testid=mobile-settings-detail], [data-testid=settings-tab-limits]')`);
  if (await page.evaluate(`!!document.querySelector('[data-testid=settings-tab-limits]')`)) {
    await page.click('[data-testid=settings-tab-limits]');
    return;
  }
  if (!await page.evaluate(`!!document.querySelector('[data-testid=mobile-usage-tab-limits]')`)) await page.click('[data-testid=settings-tab-usage]');
  await page.click('[data-testid=mobile-usage-tab-limits]');
}

/** Opens Settings on desktop (sidebar foot or title bar) or phone (list header gear). */
export async function openSettings(page: BrowserPage): Promise<void> {
  if (await page.evaluate<boolean>('innerWidth <= 720')) {
    if (!await page.evaluate(`!!document.querySelector('[data-testid=mobile-settings-home], [data-testid=mobile-settings-detail]')`)) {
      await mobileAction(page, 'mobile-settings');
    }
    return;
  }
  if (await page.evaluate(`!!document.querySelector('[data-testid=settings-search]')`)) return;
  await page.click('[data-testid=nav-settings]');
}

/**
 * A conversation a test selected through the store, shown on a phone. A phone with nothing to read stands on its
 * list, and goes back there when the conversation read leaves it (docs/phone.md): the row opens it from there.
 */
export async function showMobileChat(page: BrowserPage, threadId: string): Promise<void> {
  const list = `document.querySelector('[data-testid=mobile-list]')?.checkVisibility()`;
  // A slow runner may not have drawn either screen yet: neither is no answer.
  await page.waitFor(`!!(${list}) || !!document.querySelector('[data-testid=thread-header]')?.checkVisibility()`);
  if (!(await page.evaluate<boolean>(`!!(${list})`))) return;
  await page.click(`[data-testid="mobile-thread-${threadId}"]`);
  await page.waitFor(`!(${list})`);
}
