import { expect, vi } from 'vitest';
import { flushSync } from 'svelte';
import { mountOnFake, query, test, waitFor } from '../test/app';
import { mockPhoneViewport } from '../test/phone-width';
import { store } from '../lib/store.svelte';
import { inbox } from '../lib/inbox.svelte';
import { announcements } from '../lib/announcements.svelte';

// The shell's window, webview and events, as far as the page listens to them: nothing ever comes.
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({
  isMaximized: async () => false, isFullscreen: async () => false, onResized: async () => () => {}, onFocusChanged: async () => () => {},
}) }));
vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));

test('a shell window narrower than a phone keeps Activity and its news one press away in the title bar, the list drawer open or not', async () => {
  const viewport = mockPhoneViewport(true);
  // In the desktop shell, whose own calls the mocks above answer.
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
  try {
    await mountOnFake('/?fake=1&announcements=seed');
    // No list foot below 720 px: the bar holds Activity before Settings, the news dot on it.
    const button = query<HTMLButtonElement>('[data-testid=titlebar] [data-testid=titlebar-narrow-activity]');
    expect(button.nextElementSibling?.getAttribute('data-testid')).toBe('titlebar-settings');
    await waitFor(() => button.querySelector('[data-testid=activity-news-dot]') !== null);
    expect(document.getElementById(button.getAttribute('aria-describedby')!)!.textContent).toBe('News from Boite, 2 unread');
    expect(document.querySelector('[data-testid=nav-announcements]')).toBeNull();

    // The drawer open over the card, Activity opens in the card and the drawer gives way.
    store.sidebarOpen = true;
    flushSync();
    button.click();
    flushSync();
    expect(inbox.open).toBe(true);
    expect(store.sidebarOpen).toBe(false);
    expect(button.getAttribute('aria-current')).toBe('page');
    await waitFor(() => document.querySelector('.thread-chat [data-testid=activity-list] [data-testid=activity-news]') !== null);
    expect(query('[data-testid=titlebar] .name').textContent).toBe('Activity');
    // A card opens there and is read like on a wide window.
    query<HTMLButtonElement>('[data-testid=announcement][data-id=seed-release] [data-testid=announcement-open]').click();
    await waitFor(() => announcements.unread === 1);

    // Pressed again, the chat comes back.
    button.click();
    flushSync();
    expect(inbox.open).toBe(false);
    await waitFor(() => document.querySelector('[data-testid=activity-list]') === null);
  } finally {
    inbox.open = false;
    store.sidebarOpen = false;
    announcements.follow(null, false);
    viewport.restore();
  }
});
