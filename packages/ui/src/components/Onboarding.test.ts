import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import Onboarding from './Onboarding.svelte';
import { FakeClient } from '../lib/fake-client';
import { loadLocale, LOCALE_STORAGE_KEY, setLocaleSetting } from '../lib/i18n.svelte';
import { ONBOARDING_STORAGE_KEY, ONBOARDING_VERSION, readOnboarding, steps } from '../lib/onboarding';
import { closeTour, openTour, tourRequested, tourSeen } from '../lib/onboarding.svelte';
import { Store } from '../lib/store.svelte';
import { THEME_STORAGE_KEY } from '../lib/theme';
import { PREFS_STORAGE_KEY } from '../lib/prefs';
import { work, WORK_STORAGE_KEY } from '../lib/work-prefs.svelte';
import { PromptObserver } from '../test/resize-observer';

const shell = vi.hoisted(() => ({ linux: false }));
vi.mock('../lib/shell-platform', async (original) => ({ ...await original<typeof import('../lib/shell-platform')>(), linuxShell: () => shell.linux }));

// French is its own chunk: loaded once, the tour's language buttons switch at once.
beforeAll(() => loadLocale('fr'));

/**
 * The tour: the screens it walks, the switches it carries, and the record it
 * leaves so it opens once. Every control here writes where the Settings page
 * writes, so the checks read the same storage the settings tests read.
 */

let running: Record<string, unknown> | null = null;
let store: Store;

beforeEach(async () => {
  window.localStorage.clear();
  work.load();
  store = new Store();
  store.attach(new FakeClient({ delayMs: 0 }));
  await store.connect();
});

afterEach(() => {
  shell.linux = false;
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  window.localStorage.clear();
  setLocaleSetting('system');
  delete document.documentElement.dataset.theme;
  vi.restoreAllMocks();
  store.detach();
});

function query<T extends Element>(selector: string): T {
  const node = document.querySelector<T>(selector);
  if (!node) throw new Error(`no ${selector}`);
  return node;
}

function step(): string {
  return query<HTMLElement>('[data-testid=onboarding-step]').dataset['step'] ?? '';
}

async function open(): Promise<void> {
  running = mount(Onboarding, { target: document.body, props: { store } });
  flushSync();
  await tick();
}

async function click(testid: string): Promise<void> {
  query<HTMLButtonElement>(`[data-testid=${testid}]`).click();
  flushSync();
  await tick();
}

/** Leaving plays the exit first: the record lands once the overlay is gone. */
async function settle(): Promise<void> {
  await tick();
  flushSync();
  await tick();
}

test('demo artwork speaks the language of the tour around it', async () => {
  setLocaleSetting('fr');
  await open();
  expect(query('[data-testid=onboarding-animation]').textContent).toContain('Créer mon portfolio');
  await click('onboarding-dot-agents');
  await click('onboarding-example-voice');
  expect(query('[data-testid=onboarding-animation]').textContent).toContain('Rends les boutons plus lisibles');
  expect(query('[data-testid=onboarding-animation]').textContent).not.toContain('Build my portfolio');
  await click('onboarding-animation-pause');
  expect(query('[data-testid=onboarding-animation-pause]').getAttribute('aria-label')).toBe('Reprendre');
  expect(query('[data-testid=onboarding-animation-replay]').getAttribute('aria-label')).toBe('Rejouer');
  expect(query('[data-testid=onboarding-next]').textContent).toContain('Suivant');
});

test('its first screen names the key that finds everything, and where every shortcut is listed', async () => {
  await open();
  expect(step()).toBe('welcome');
  expect(query('[data-testid=onboarding-palette]').textContent).toBe('Ctrl+K finds any conversation, message or command, and Settings, Keyboard lists every shortcut.');
});

test('the tour walks its screens, the dots follow, and its last Next closes it', async () => {
  const screens = steps();
  await open();

  expect(step()).toBe('welcome');
  expect(document.querySelector('header .count')).toBeNull();
  expect(query<HTMLButtonElement>('[data-testid=onboarding-back]').disabled).toBe(true);
  expect(document.querySelectorAll('.dots .dot').length).toBe(screens.length);

  for (let at = 1; at < screens.length; at++) {
    await click('onboarding-next');
    expect(step()).toBe(screens[at]);
    expect(query(`[data-testid=onboarding-dot-${screens[at]}]`).getAttribute('aria-current')).toBe('step');
  }

  // The analytics question is not a screen: it waits for a quiet moment after a first answer (TelemetryAsk.svelte).
  expect(step()).toBe('quiet');
  expect(document.querySelector('[data-testid^=onboarding-telemetry]')).toBeNull();
  expect(readOnboarding()).toBeNull();
  expect(query('[data-testid=onboarding-next]').textContent?.trim()).toBe("Let's Boite");

  await click('onboarding-next');
  await settle();

  expect(document.querySelector('[data-testid=onboarding]')).toBeNull();
  expect(tourSeen()).toBe(true);
  expect(JSON.parse(window.localStorage.getItem(ONBOARDING_STORAGE_KEY) ?? 'null')).toMatchObject({ version: ONBOARDING_VERSION });
});

test('a dot jumps to its screen and Back walks the way it came', async () => {
  await open();

  await click('onboarding-dot-reach');
  expect(step()).toBe('reach');

  await click('onboarding-back');
  expect(step()).toBe('usage');
});

test('the language switch changes the tour it is on, and the choice is the settings one', async () => {
  await open();

  expect(query('[data-testid=onboarding-next]').textContent?.trim()).toBe('Next');

  await click('onboarding-locale-fr');
  // The press lights at once; the tour speaks it at the next frame.
  expect(query('[data-testid=onboarding-locale-fr]').getAttribute('aria-pressed')).toBe('true');
  await vi.waitFor(() => expect(window.localStorage.getItem(LOCALE_STORAGE_KEY)).toBe('fr'));
  flushSync();

  expect(document.documentElement.lang).toBe('fr');
  expect(query('[data-testid=onboarding-next]').textContent?.trim()).toBe('Suivant');

  await click('onboarding-locale-system');
  await vi.waitFor(() => expect(window.localStorage.getItem(LOCALE_STORAGE_KEY)).toBe('system'));
  flushSync();
  expect(query('[data-testid=onboarding-next]').textContent?.trim()).toBe('Next');
});

test('the theme switch writes the same key the appearance page writes', async () => {
  await open();

  await click('onboarding-theme-light');

  expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('light');
  expect(document.documentElement.dataset.theme).toBe('light');
  expect(query('[data-testid=onboarding-theme-light]').getAttribute('aria-pressed')).toBe('true');
});

test('Escape inside the tour leaves it, and the device remembers it either way', async () => {
  await open();
  expect(document.querySelector('[data-testid=onboarding]')).not.toBeNull();

  query('[data-testid=onboarding-next]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  await settle();

  expect(document.querySelector('[data-testid=onboarding]')).toBeNull();
  expect(tourSeen()).toBe(true);
  expect(window.localStorage.getItem(ONBOARDING_STORAGE_KEY)).not.toBeNull();
});

test('usage and reach explain themselves without delayed account lists or exits', async () => {
  await open();
  await click('onboarding-dot-usage');

  await new Promise((resolve) => setTimeout(resolve, 0));
  flushSync();
  await tick();
  const switches = document.querySelectorAll('[data-testid^=onboarding-quota-]');
  expect(switches.length).toBe(0);
  expect(document.body.textContent).toContain('24% used');
  expect(document.body.textContent).toContain('5-hour limit');
  expect(document.body.textContent).toContain('Hover the Boite icon');

  await click('onboarding-dot-reach');
  expect(document.querySelector('[data-testid=onboarding-pair]')).toBeNull();
  expect(document.querySelector('[data-testid=onboarding-machines]')).toBeNull();
  expect(readOnboarding()).toBeNull();
});

test('the voice screen says where the core stands instead of describing dictation in the air', async () => {
  await open();
  await click('onboarding-dot-agents');
  await click('onboarding-example-voice');

  // The fake core answers `speech.status` with an engine already installed.
  await new Promise((resolve) => setTimeout(resolve, 0));
  flushSync();
  await tick();

  expect(query('[data-testid=onboarding-voice-ready]').textContent).toContain('Dictation is ready');
  expect(document.querySelector('[data-testid=onboarding-voice]')).toBeNull();
});

test('the panel example shows changes beside chat instead of a keybinding list', async () => {
  await open();
  await click('onboarding-dot-agents');
  await click('onboarding-example-panel');

  const keys = [...document.querySelectorAll('[data-testid=onboarding-step] kbd')].map((node) => node.textContent?.trim());
  expect(keys).toEqual([]);
  expect(query('[data-testid=onboarding-scene]').getAttribute('data-scene')).toBe('panel');
  expect(readOnboarding()).toBeNull();
});

test('the demo parts mark the playing one as the current step, say what it shows, and dictation keeps word spacing', async () => {
  await open();
  await click('onboarding-dot-agents');
  for (const demo of ['agents', 'voice', 'panel']) {
    const part = query(`[data-testid=onboarding-example-${demo}]`);
    expect(part.tagName).toBe('BUTTON');
    // A part of one demo, not an answer: nothing in it reads as a toggle to pick.
    expect(part.hasAttribute('aria-pressed')).toBe(false);
    expect(part.getAttribute('aria-current')).toBe(demo === 'agents' ? 'step' : null);
  }
  expect(query('[data-testid=onboarding-example-lead]').textContent).toContain('another agent');
  await click('onboarding-example-voice');
  expect(query('[data-testid=onboarding-example-voice]').getAttribute('aria-current')).toBe('step');
  expect(query('[data-testid=onboarding-example-agents]').classList.contains('past')).toBe(true);
  expect(query('[data-testid=onboarding-example-lead]').textContent).toContain('microphone');
  expect(query('[data-testid=onboarding-scene]').textContent).toContain('Make the buttons easier to read');
  expect(query('[data-testid=onboarding-scene]').textContent).not.toContain('Illustration');
  expect(query('[data-testid=onboarding-animation-replay]').getAttribute('aria-label')).toBe('Replay');
});

test('skipping at the first screen counts as seen, the same as finishing it', async () => {
  await open();
  expect(step()).toBe('welcome');
  expect(document.documentElement.hasAttribute('data-tour-docked')).toBe(true);

  await click('onboarding-skip');
  await settle();

  expect(document.querySelector('[data-testid=onboarding]')).toBeNull();
  expect(document.documentElement.hasAttribute('data-tour-docked')).toBe(false);
  expect(tourSeen()).toBe(true);
  expect(readOnboarding()?.version).toBe(ONBOARDING_VERSION);
  // Asking for it again puts it back without forgetting that it was seen.
  openTour();
  expect(tourRequested()).toBe(true);
  closeTour();
  expect(tourSeen()).toBe(true);
});

test('voice setup failures stay in the tour and preserve their message across status reads', async () => {
  const client = store.client!;
  const call = client.call.bind(client);
  const calls: string[] = [];
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: never) => {
    calls.push(method);
    if (method === 'speech.status') return { ready: false, localReady: false, installing: false, canInstallRuntime: true, engine: 'local' };
    if (method === 'speech.install') throw new Error('download unavailable');
    return call(method as never, params);
  }) as typeof client.call);
  await open();
  await click('onboarding-dot-agents');
  await click('onboarding-example-voice');
  await new Promise(resolve => setTimeout(resolve, 0)); flushSync();
  expect(calls).not.toContain('speech.install');
  await click('onboarding-voice-install');
  await new Promise(resolve => setTimeout(resolve, 0)); flushSync();
  expect(query('[role=alert]').textContent).toContain('download unavailable');
  expect(document.querySelector('[data-testid=onboarding]')).not.toBeNull();
  expect(store.page).not.toBe('settings');
  await click('onboarding-next');
  expect(step()).toBe('usage');
});

test('a finished demo part moves on by itself, except while the dictation row holds the focus', async () => {
  const client = store.client!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: never) => {
    if (method === 'speech.status') return { ready: false, localReady: false, installing: false, canInstallRuntime: true, engine: 'local' };
    return call(method as never, params);
  }) as typeof client.call);
  // jsdom runs no animation: an empty list lets the scene's end event count as its end.
  Object.defineProperty(Element.prototype, 'getAnimations', { configurable: true, value: () => [] });
  try {
    await open();
    await click('onboarding-dot-agents');
    await click('onboarding-example-voice');
    await new Promise(resolve => setTimeout(resolve, 0)); flushSync();
    const scene = () => query<HTMLElement>('[data-testid=onboarding-scene]').dataset.scene;
    const end = async () => { query('[data-testid=onboarding-animation]').dispatchEvent(new Event('animationend', { bubbles: true })); flushSync(); await new Promise(resolve => setTimeout(resolve, 1_700)); flushSync(); };
    // Moving on would take the focused Install button away from under the keyboard.
    query<HTMLButtonElement>('[data-testid=onboarding-voice-install]').focus();
    flushSync();
    await end();
    expect(scene()).toBe('voice');
    expect(document.activeElement).toBe(query('[data-testid=onboarding-voice-install]'));
    query<HTMLElement>('h1').focus();
    flushSync();
    await end();
    expect(scene()).toBe('panel');
  } finally { delete (Element.prototype as { getAnimations?: unknown }).getAnimations; }
}, 10_000);

test('the second screen asks who is using Boite and writes the preset at once', async () => {
  await open();
  await click('onboarding-next');
  expect(step()).toBe('profile');
  expect(query('[data-testid=onboarding-profile-everyday]').textContent).toContain("I'm not a developer! Don't confuse me with code and commands!");
  expect(query('[data-testid=onboarding-profile-developer]').textContent).toContain("I'm a developer, give me the works.");

  store.prefs = { ...store.prefs, permissionMode: 'bypassPermissions' };
  await click('onboarding-profile-everyday');
  expect(query('[data-testid=onboarding-profile-everyday]').getAttribute('aria-pressed')).toBe('true');
  expect(JSON.parse(window.localStorage.getItem(WORK_STORAGE_KEY) ?? 'null')).toEqual({ profile: 'everyday', startIn: 'drafts', panel: 'files', hidden: ['header.terminal', 'panel.trace'] });
  // The everyday answer asks before each action.
  expect(JSON.parse(window.localStorage.getItem(PREFS_STORAGE_KEY) ?? 'null')).toMatchObject({ permissionMode: 'default' });

  // Changing the answer rewrites the whole preset, and skipping keeps it.
  await click('onboarding-profile-developer');
  expect(query('[data-testid=onboarding-profile-everyday]').getAttribute('aria-pressed')).toBe('false');
  await click('onboarding-skip');
  await settle();
  expect(JSON.parse(window.localStorage.getItem(WORK_STORAGE_KEY) ?? 'null')).toEqual({ profile: 'developer', startIn: 'project', panel: 'changes', hidden: [] });
});

test('at phone width the tour is two screens: no profile question, no host switch, no consent', async () => {
  vi.spyOn(window, 'matchMedia').mockImplementation(query => ({ matches: query.includes('max-width: 720px'), media: query, addEventListener() {}, removeEventListener() {} }) as unknown as MediaQueryList);
  await open();

  expect([...document.querySelectorAll('.dot')].map(dot => dot.getAttribute('data-testid'))).toEqual(['onboarding-dot-welcome', 'onboarding-dot-reach']);
  expect(document.querySelector('[data-testid=onboarding-theme-light]')).not.toBeNull();

  await click('onboarding-next');
  expect(step()).toBe('reach');
  expect(query('#onboarding-title').textContent).toBe('Your computer does the work');
  expect(query('[data-testid=onboarding-next]').textContent?.trim()).toBe("Let's Boite");

  await click('onboarding-next');
  await settle();
  expect(readOnboarding()).toMatchObject({ version: ONBOARDING_VERSION });
  expect(work.current.profile).toBeNull();
});

test('a phone turned sideways, wider than the phone layout, still gets the two phone screens', async () => {
  vi.spyOn(window, 'matchMedia').mockImplementation(query => ({ matches: query === '(pointer: coarse) and (max-height: 500px)', media: query, addEventListener() {}, removeEventListener() {} }) as unknown as MediaQueryList);
  await open();
  expect([...document.querySelectorAll('.dot')].map(dot => dot.getAttribute('data-testid'))).toEqual(['onboarding-dot-welcome', 'onboarding-dot-reach']);
});

test('the tour drops a whip that is out, so its canvas never draws over the tour', async () => {
  const { whip } = await import('../lib/whip.svelte');
  whip.throw(10, 10);
  await open();
  expect(whip.held).toBe(false);
});

test('the tour is a card beside the workspace: no modal, no trap, the message box keeps the keyboard', async () => {
  const composer = document.createElement('textarea');
  composer.dataset.testid = 'composer-input';
  document.body.append(composer);
  composer.focus();
  await open();

  const card = query<HTMLElement>('[data-testid=onboarding]');
  // Nothing marks the page under it inert, and nothing lays a scrim over it.
  expect(card.getAttribute('role')).not.toBe('dialog');
  expect(card.hasAttribute('aria-modal')).toBe(false);
  expect(document.querySelector('.scrim')).toBeNull();
  expect(card.getAttribute('aria-labelledby')).toBe('onboarding-title');
  // A first launch leaves the keyboard in the message box, and keys typed there stay its own.
  expect(document.activeElement).toBe(composer);
  composer.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  await settle();
  expect(document.querySelector('[data-testid=onboarding]')).not.toBeNull();
  // Tab leaves the card's last button for the page rather than wrapping inside it.
  query<HTMLButtonElement>('[data-testid=onboarding-next]').focus();
  const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
  document.activeElement!.dispatchEvent(tab);
  expect(tab.defaultPrevented).toBe(false);

  // Navigating inside it moves the keyboard to the new heading.
  await click('onboarding-next');
  await settle();
  expect(document.activeElement).toBe(query('h1'));

  // One click on its X closes it from any screen, and the keyboard goes back to the message box.
  await click('onboarding-skip');
  await settle();
  expect(document.querySelector('[data-testid=onboarding]')).toBeNull();
  expect(tourSeen()).toBe(true);
  expect(document.activeElement).toBe(composer);
});

test('asked for again from the palette or Settings, the tour takes the keyboard on Next', async () => {
  openTour();
  await open();
  // Return moves on at once, with nothing to guess first.
  expect(document.activeElement).toBe(query('[data-testid=onboarding-next]'));
  closeTour();
});

test('a screen cut by a short window fades under the footer until scrolled to its end', async () => {
  vi.stubGlobal('ResizeObserver', PromptObserver);
  const height = (name: 'scrollHeight' | 'clientHeight', value: number) => vi.spyOn(HTMLElement.prototype, name, 'get').mockImplementation(function (this: HTMLElement) { return this.classList.contains('screen') ? value : 0; });
  height('scrollHeight', 900);
  height('clientHeight', 400);
  await open();
  const footer = query('[data-testid=onboarding-footer]');
  expect(footer.classList.contains('more')).toBe(true);
  const screen = query('[data-testid=onboarding-step]');
  Object.defineProperty(screen, 'scrollTop', { configurable: true, value: 500 });
  screen.dispatchEvent(new Event('scroll'));
  flushSync();
  expect(footer.classList.contains('more')).toBe(false);
});

test('the usage screen marks its limit as an example, not the plan of whoever reads it', async () => {
  await open();
  await click('onboarding-dot-usage');
  expect(query('[data-testid=onboarding-usage-example]').textContent).toBe('Example');
});

test('a double click on Next or Back moves one screen, never past the profile question', async () => {
  await open();
  const next = query<HTMLButtonElement>('[data-testid=onboarding-next]');
  next.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
  next.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 2 }));
  flushSync();
  await tick();
  expect(step()).toBe('profile');
  // Return on the focused button clicks with no count: each one is a screen.
  await click('onboarding-next');
  expect(step()).toBe('agents');
  const back = query<HTMLButtonElement>('[data-testid=onboarding-back]');
  back.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
  back.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 2 }));
  flushSync();
  await tick();
  expect(step()).toBe('profile');
});

test('in the Linux app, whose webview grants no microphone, the dictation part offers no download', async () => {
  shell.linux = true;
  const calls = vi.spyOn(store.client!, 'call');
  await open();
  await click('onboarding-dot-agents');
  await click('onboarding-example-voice');
  await new Promise((resolve) => setTimeout(resolve, 0));
  flushSync();
  await tick();
  expect(query('[data-testid=onboarding-voice-linux]').textContent).toContain('Linux app');
  expect(document.querySelector('[data-testid=onboarding-voice-install]')).toBeNull();
  expect(calls.mock.calls.some(([method]) => method === 'speech.status')).toBe(false);
});

/** A store on a fake core of its own, for the agents step's "On this computer" rows. */
async function storeWith(options: ConstructorParameters<typeof FakeClient>[0]): Promise<void> {
  store.detach();
  store = new Store();
  store.attach(new FakeClient({ delayMs: 0, ...options }));
  await store.connect();
}

function foundRows(): { provider: string; state: string; text: string }[] {
  return [...document.querySelectorAll<HTMLElement>('[data-testid=onboarding-found-row]')]
    .map(row => ({ provider: row.dataset['provider'] ?? '', state: row.dataset['state'] ?? '', text: row.textContent?.trim() ?? '' }));
}

test('the agents step says which agents this computer has, signed in with the address blurred or not, and the scenes stay made up', async () => {
  await storeWith({ uninstalled: true, foundAgents: true });
  await open();
  await click('onboarding-dot-agents');

  expect(query('[data-testid=onboarding-found]').textContent).toContain('On this computer');
  expect(foundRows().map(({ provider, state }) => [provider, state])).toEqual([['claude', 'signed-in'], ['codex', 'signed-out']]);
  const identity = query('[data-testid=onboarding-found-row][data-provider=claude] [data-testid=private-email]');
  expect(identity.textContent).toBe('you@example.com');
  expect(identity.classList.contains('private-email')).toBe(true);
  expect(foundRows()[1]!.text).toContain('Not signed in');
  expect(query('[data-testid=onboarding-scene]').textContent).not.toContain('you@example.com');
  expect(document.querySelector('[data-testid=onboarding-found-more]')).toBeNull();

  // Not signed in: the row is the way to Settings, Providers, by click or keyboard.
  const signIn = query<HTMLButtonElement>('[data-testid=onboarding-found-row][data-provider=codex] button');
  signIn.click();
  flushSync();
  expect(store.page).toBe('settings');
  expect(store.settingsTab).toBe('accounts');
  expect(document.querySelector('[data-testid=onboarding-found-row][data-provider=claude] button')).toBeNull();
});

test('a free agent is ready after signed-in agents, without claiming a login or offering one', async () => {
  await storeWith({ uninstalled: true, foundAgents: true, freeAgent: true });
  await open();
  await click('onboarding-dot-agents');

  const rows = foundRows();
  expect(rows.map(row => row.state)).toEqual(['signed-in', 'signed-in', 'ready', 'signed-out']);
  expect(rows[2]).toMatchObject({ provider: 'opencode-v2', text: expect.stringContaining('Ready') });
  const free = query('[data-testid=onboarding-found-row][data-provider=opencode-v2]');
  expect(free.querySelector('button, [data-testid=onboarding-found-identity]')).toBeNull();
});

test('the agents step shows at most four agents, signed in first, then how many more', async () => {
  await open();
  await click('onboarding-dot-agents');

  const rows = foundRows();
  expect(rows).toHaveLength(4);
  expect(rows.every(row => row.state === 'signed-in')).toBe(true);
  const listed = store.offeredProviders.filter(provider => provider.available || store.accountsOf(provider.id).length > 0).length;
  expect(query('[data-testid=onboarding-found-more]').textContent?.trim()).toBe(`+${listed - 4}`);
});

test('with no agent found the agents step says so in one line that opens Providers', async () => {
  await storeWith({ uninstalled: true });
  await open();
  await click('onboarding-dot-agents');

  expect(foundRows()).toEqual([]);
  const none = query<HTMLButtonElement>('[data-testid=onboarding-found-none]');
  expect(none.textContent?.trim()).toBe('No agent found yet');
  none.click();
  flushSync();
  expect(store.settingsTab).toBe('accounts');
});

test('a paired device reads what the computer has without a way to Settings it cannot open', async () => {
  await storeWith({ uninstalled: true, foundAgents: true, principal: 'session' });
  await open();
  await click('onboarding-dot-agents');

  expect(foundRows().map(row => row.state)).toEqual(['signed-in', 'signed-out']);
  expect(document.querySelector('[data-testid=onboarding-found] button')).toBeNull();
});
