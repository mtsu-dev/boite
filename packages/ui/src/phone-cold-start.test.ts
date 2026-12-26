import { expect, test, vi } from 'vitest';
import { mount, unmount } from 'svelte';

const held = vi.hoisted(() => { let let_go!: () => void; return { until: new Promise<void>((done) => { let_go = done; }), release: () => let_go() }; });
vi.mock('./components/Sidebar.svelte', async (original) => { await held.until; return original(); });
const { default: App } = await import('./App.svelte');
const { store } = await import('./lib/store.svelte');
const { closeTour } = await import('./lib/onboarding.svelte');

test('on a phone, the drawer that is still loading takes no room beside the conversation', async () => {
  vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('max-width: 720px'), media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false }));
  window.localStorage.clear();
  window.history.replaceState(null, '', '/?fake=1&open=recent');
  closeTour();
  const target = document.body.appendChild(document.createElement('div'));
  const app = mount(App, { target });
  try {
    await vi.waitFor(() => expect(document.querySelector('[data-testid=chat]')).not.toBeNull(), { timeout: 12_000 });
    expect(store.booted).toBe(true);
    const notice = () => document.querySelector('.body > [data-testid=deferred-loading]');
    expect(notice()).toBeNull();
    store.sidebarOpen = true;
    await vi.waitFor(() => expect(notice()?.classList.contains('floating')).toBe(true));
    held.release();
    await vi.waitFor(() => expect(document.querySelector('.body > [data-testid=deferred-loading]')).toBeNull(), { timeout: 12_000 });
  } finally {
    held.release();
    unmount(app, { outro: false });
    target.remove();
    vi.unstubAllGlobals();
  }
}, 30_000);
