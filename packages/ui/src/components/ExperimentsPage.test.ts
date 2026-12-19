import { afterEach, beforeEach, expect, onTestFinished, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { EXPERIMENT_IDS, EXPERIMENT_STAGES, isSettingExperiment, listedExperiments, withFinished } from '@boite/contracts';
import ExperimentsPage from './ExperimentsPage.svelte';
import SettingsShell from './SettingsShell.svelte';
import { DESKTOP_STORAGE_KEY, EXPERIMENTS_STORAGE_KEY, chosenExperiments, desktopHeard, followDesktopOf, heardBuild, heardDesktop, isExperimentEnabled, readExperiments, setExperiment, writeExperiments } from '../lib/experiments';
import { experimentOn, experimentsShown } from '../lib/experiments.svelte';
import { navOf, desktopPage, phonePage } from '../lib/settings-tabs';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';

let running: Record<string, unknown> | null = null;

beforeEach(() => {
  window.localStorage.clear();
});

/** A core that runs experiments (a Nightly) and one that does not (a Release). */
const NIGHTLY = '2.0.0-nightly.20261111.1';
const RELEASE = '2.0.0';
const ALL = [...EXPERIMENT_IDS];
const APP = ALL.filter(id => !isSettingExperiment(id));
/** The finished features: each is in force in every build. */
const FINISHED = EXPERIMENT_IDS.filter((id) => EXPERIMENT_STAGES[id] === 'release');

test('desktop and phone hide experimental settings in Release and offer them on the Nightly Experiments page', async () => {
  const ids = ['contacts', 'auto-goal', 'device-stream', 'codex-computer-use'];
  // Both background switches stay in System (checked below); the rows here left General and Advanced.
  const oldRows = ['setting-contacts', 'setting-auto-goals', 'auto-goal-min-chars', 'device-stream-on'];
  const get = <T extends Element = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`);
  const settle = async () => { for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); } };
  onTestFinished(() => { vi.unstubAllGlobals(); });
  Element.prototype.scrollIntoView ??= vi.fn();
  for (const version of [RELEASE, NIGHTLY]) {
    for (const phone of [false, true]) {
      vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), {
        media, matches: phone && media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {},
      }));
      const client = new FakeClient({ delayMs: 0, version });
      const store = new Store();
      try {
        followDesktopOf(store);
        store.attach(client);
        await store.connect();
        running = mount(SettingsShell, { target: document.body, props: { store } });
        await settle();
        expect(!!get('settings-tab-experiments')).toBe(version === NIGHTLY);
        for (const section of ['agent-replies', 'auto-compact']) {
          store.showSettings(section === 'agent-replies' ? 'general' : 'advanced', section);
          await settle();
          for (const id of oldRows) expect(get(id), `${version} ${phone ? 'phone' : 'desktop'} ${id}`).toBeNull();
        }
        expect(get('background-compaction-on')).not.toBeNull();
        get('compaction-target-agent')!.click();
        await vi.waitFor(() => expect(get('compaction-customize')).not.toBeNull());
        expect(get('background-compaction-on')).not.toBeNull();
        store.showSettings('experiments');
        await settle();
        if (version === RELEASE) expect(get('experiments-page')).toBeNull();
        else {
          expect(get('experiment-background-compaction')).toBeNull();
          for (const id of ids) expect(get(`experiment-${id}`)).not.toBeNull();
          // One card of this device and one of the machine: neither is the page's, so each says where it applies.
          const tags = [...document.querySelectorAll<HTMLElement>('[data-testid=experiments-page] [data-testid=card-scope]')];
          expect(tags.map((tag) => tag.dataset.kind), phone ? 'phone' : 'desktop').toEqual(['device', 'machine']);
          setExperiment('auto-goal', true);
          expect(isExperimentEnabled('auto-goal')).toBe(false);
          get<HTMLInputElement>('experiment-auto-goal')!.click();
          await vi.waitFor(() => expect(get('auto-goal-min-chars')).not.toBeNull());
          expect(await client.call('settings.get', {})).toMatchObject({ autoGoals: true });
          expect(experimentOn('auto-goal')).toBe(true);
          const contacts = get<HTMLInputElement>('experiment-contacts')!;
          for (const on of [true, false]) {
            contacts.click();
            await vi.waitFor(() => expect(store.settings?.contacts).toBe(on));
          }
          // With automatic goals on, their threshold shows on Experiments and still not in General.
          store.showSettings('general', 'agent-replies');
          await settle();
          for (const id of ['setting-auto-goals', 'auto-goal-min-chars']) expect(get(id), `${phone ? 'phone' : 'desktop'} ${id} on`).toBeNull();
        }
      } finally {
        if (running) await unmount(running, { outro: false });
        running = null;
        store.detach();
        client.close();
        followDesktopOf(null);
      }
    }
  }
});

/** The primary machine's core says its version, as a hello does. */
function primarySays(version: string): object {
  const owner = {};
  followDesktopOf(owner);
  onTestFinished(() => followDesktopOf(null));
  heardBuild(owner, version);
  return owner;
}

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  window.localStorage.clear();
  // Through the writer, so the reactive mirror forgets the build a test named.
  writeExperiments([]);
  window.localStorage.clear();
});

test('a finished feature is on in every build and experiments have their switches from a Nightly up', async () => {
  expect(readExperiments()).toEqual(FINISHED);
  window.localStorage.setItem(EXPERIMENTS_STORAGE_KEY, '["goal2","whip","draft-backdrop","discord-presence"]');
  primarySays(RELEASE);
  expect(readExperiments()).toEqual(FINISHED);
  expect(experimentsShown()).toBe(false);
  // The tab is absent from the nav, desktop and phone, and a route to it lands on Home.
  expect(navOf('advanced', true)).not.toContain('experiments');
  expect(desktopPage('experiments', true)).toBe('home');
  expect(phonePage('experiments', null, true)).toBe('home');
  // A Release has no switch to flip: the stored choice stays as it was.
  setExperiment('draft-backdrop', false);
  // The rich presence left the experiments for a setting in General: its old id is dropped like the others.
  expect(chosenExperiments()).toEqual(['draft-backdrop']);

  // The same device on a Nightly finds its switch as it left it.
  primarySays(NIGHTLY);
  expect(readExperiments()).toEqual([...FINISHED, 'draft-backdrop']);
  expect(experimentsShown()).toBe(true);
  expect(navOf('advanced', true)).toContain('experiments');
  expect(desktopPage('experiments', true)).toBe('experiments');
  // A finished feature has no switch, on any build.
  setExperiment('resident-agents', false);
  expect(readExperiments()).toEqual([...FINISHED, 'draft-backdrop']);

  running = mount(ExperimentsPage, { target: document.body, props: { store: new Store() } });
  flushSync();
  await tick();
  const switches = () => [...document.querySelectorAll<HTMLInputElement>('input[data-testid^=experiment-]')];
  expect(switches().map((node) => node.dataset['testid']).sort()).toEqual(listedExperiments(NIGHTLY).map(id => `experiment-${id}`).sort());
  const backdrop = () => document.querySelector<HTMLInputElement>('input[data-testid=experiment-draft-backdrop]')!;
  expect(backdrop().checked).toBe(true);
  expect(backdrop().closest('label')?.textContent).toContain(strings.experiments['draft-backdrop'].title);
  // No switch and no preview of the rich presence here: it has its own card in General.
  expect(document.querySelector('[data-testid=experiment-discord-presence]')).toBeNull();
  expect(document.querySelector('[data-testid=presence-settings]')).toBeNull();
  backdrop().click();
  flushSync();
  await tick();
  expect(backdrop().checked).toBe(false);
  expect(readExperiments()).toEqual(FINISHED);
});

test('a phone keeps the list its desktop app chose, and has the experiment of it once its core runs experiments', async () => {
  const client = new FakeClient({ delayMs: 0, version: RELEASE });
  const store = new Store();
  followDesktopOf(store);
  onTestFinished(() => { followDesktopOf(null); store.detach(); client.close(); });
  // The core says both: the list in force, as an app from before the stages reads it, and the list as chosen beside it.
  client.reportDesktopExperiments(ALL);
  store.attach(client);
  await store.connect();
  for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); }
  expect(JSON.parse(window.localStorage.getItem(DESKTOP_STORAGE_KEY)!).experiments).toEqual(ALL);
  // A Release core cuts the experiment from what is in force, never from what was chosen.
  expect(readExperiments()).toEqual(FINISHED);
  expect(await client.call('client.preferences', { app: 'app-old-0001', language: 'en', experiments: [], labels: {} })).toEqual({ ok: true, desktop: withFinished(FINISHED), desktopChosen: withFinished(ALL) });
  const said: unknown[] = [];
  client.on('client.desktopExperiments', (payload) => said.push(payload));
  client.reportDesktopExperiments(ALL);
  for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); }
  // Both lists also name the finished ids, for a phone older than the core; this app keeps only the ones it knows.
  expect(said).toEqual([{ experiments: withFinished(FINISHED), chosen: withFinished(ALL) }]);
  expect(chosenExperiments()).toEqual(APP);
  heardBuild(store, NIGHTLY);
  expect(readExperiments()).toEqual(APP);
});

test('the followed cache keeps the chosen list a new core sends, and the historic list of a core from before it', () => {
  const owner = {};
  followDesktopOf(owner);
  onTestFinished(() => followDesktopOf(null));
  heardBuild(owner, RELEASE);
  heardDesktop(owner, desktopHeard({ experiments: ALL, chosen: ['resident-agents'] }), 'core-a');
  expect(JSON.parse(window.localStorage.getItem(DESKTOP_STORAGE_KEY)!).experiments).toEqual(['resident-agents']);
  // A core from before the separate field says one list only: that one is kept.
  heardDesktop(owner, desktopHeard({ experiments: [] }), 'core-a');
  expect(JSON.parse(window.localStorage.getItem(DESKTOP_STORAGE_KEY)!).experiments).toEqual([]);
  expect(desktopHeard({ desktop: null })).toBeNull();
  expect(desktopHeard({ desktop: ALL, desktopChosen: [] })).toEqual([]);
});

test('a core that has heard no desktop app keeps its own set, not another machine\'s', () => {
  // An id since finished and removed is dropped from what storage holds.
  window.localStorage.setItem(EXPERIMENTS_STORAGE_KEY, '["whip", "resident-agents"]');
  const owner = {};
  followDesktopOf(owner);
  onTestFinished(() => followDesktopOf(null));
  heardDesktop(owner, [], 'core-a');
  heardDesktop(owner, null, 'core-a');
  expect(chosenExperiments()).toEqual([]);
  heardDesktop(owner, null, 'core-b');
  expect(chosenExperiments()).toEqual(['resident-agents']);
});

test('the desktop app follows no one', async () => {
  const shell = window as unknown as { __TAURI_INTERNALS__?: unknown };
  shell.__TAURI_INTERNALS__ = {};
  onTestFinished(() => { delete shell.__TAURI_INTERNALS__; followDesktopOf(null); });
  const owner = {};
  followDesktopOf(owner);
  heardDesktop(owner, ['resident-agents']);
  running = mount(ExperimentsPage, { target: document.body, props: { store: new Store() } });
  flushSync();
  await tick();
  expect(document.querySelector('[data-testid=experiments-follow]')).toBeNull();
  expect(chosenExperiments()).toEqual([]);
});

test('a phone marks each switch it takes from the machine by its name, and a switch of its own as Local with the way back to that machine\'s value', async () => {
  const client = new FakeClient({ delayMs: 0, version: NIGHTLY });
  const store = new Store();
  followDesktopOf(store);
  onTestFinished(() => { followDesktopOf(null); store.detach(); client.close(); });
  const [a, b] = listedExperiments(NIGHTLY).filter((id) => !isSettingExperiment(id));
  // The machine's desktop app has one switch on; this phone has none of its own yet.
  client.reportDesktopExperiments([a!]);
  store.attach(client);
  await store.connect();
  running = mount(ExperimentsPage, { target: document.body, props: { store } });
  const settle = async () => { for (let i = 0; i < 5; i++) { await Promise.resolve(); flushSync(); } };
  await settle();
  const get = <T extends HTMLElement = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`);
  const machine = store.core!.hostname;
  const follow = get<HTMLInputElement>('experiments-follow')!;
  expect(follow.closest('label')?.textContent).toContain(`Same as ${machine}`);
  expect(follow.checked).toBe(true);
  // Following, every switch says where its value comes from.
  for (const id of [a!, b!]) {
    expect(get(`experiment-origin-${id}`)?.textContent).toBe(`From ${machine}`);
    expect(get(`experiment-use-machine-${id}`)).toBeNull();
  }

  // Two flips of its own: both are this device's exceptions, each with its way back.
  get<HTMLInputElement>(`experiment-${b}`)!.click();
  get<HTMLInputElement>(`experiment-${a}`)!.click();
  await settle();
  expect(follow.checked).toBe(false);
  for (const id of [a!, b!]) {
    expect(get(`experiment-origin-${id}`)?.dataset.origin).toBe('local');
    expect(get(`experiment-origin-${id}`)?.textContent).toBe('Local');
    expect(get(`experiment-use-machine-${id}`)?.textContent?.trim()).toBe(`Use ${machine}'s value`);
  }
  expect(get(`experiment-origin-${b}`)?.title).toBe(`Only on this device: ${machine} has it off. Other devices keep their own.`);

  // A later desktop report changes which switches differ without changing this device's choices.
  client.reportDesktopExperiments([a!, b!]);
  await settle();
  expect(get(`experiment-use-machine-${b}`)).toBeNull();
  expect(get<HTMLInputElement>(`experiment-${b}`)!.checked).toBe(true);
  expect(follow.checked).toBe(false);
  client.reportDesktopExperiments([a!]);
  await settle();

  // Back to the machine's value for one: that switch alone changes, the other stays this device's own.
  get<HTMLButtonElement>(`experiment-use-machine-${b}`)!.click();
  await settle();
  expect(get<HTMLInputElement>(`experiment-${b}`)!.checked).toBe(false);
  expect(get(`experiment-origin-${b}`)).toBeNull();
  expect(get(`experiment-origin-${a}`)?.dataset.origin).toBe('local');
  expect(follow.checked).toBe(false);
  // The last one back, the device follows the machine again; the machine's own list never moved.
  get<HTMLButtonElement>(`experiment-use-machine-${a}`)!.click();
  await settle();
  expect(get<HTMLInputElement>(`experiment-${a}`)!.checked).toBe(true);
  expect(follow.checked).toBe(true);
  expect(get(`experiment-origin-${a}`)?.textContent).toBe(`From ${machine}`);
  expect(JSON.parse(window.localStorage.getItem(DESKTOP_STORAGE_KEY)!).experiments).toEqual([a]);
});

test('the machine\'s first report, heard while the page is open, marks the switches it gives even when it changes none of them', async () => {
  const client = new FakeClient({ delayMs: 0, version: NIGHTLY });
  const store = new Store();
  followDesktopOf(store);
  onTestFinished(() => { followDesktopOf(null); store.detach(); client.close(); });
  const [a] = listedExperiments(NIGHTLY).filter((id) => !isSettingExperiment(id));
  store.attach(client);
  await store.connect();
  running = mount(ExperimentsPage, { target: document.body, props: { store } });
  const settle = async () => { for (let i = 0; i < 5; i++) { await Promise.resolve(); flushSync(); } };
  await settle();
  const origin = () => document.querySelector(`[data-testid="experiment-origin-${a}"]`);
  expect(origin()).toBeNull();
  // The machine's desktop app reports the set this device already shows: nothing flips, yet now it is the machine's.
  client.reportDesktopExperiments([]);
  await settle();
  expect(origin()?.textContent).toBe(`From ${store.core!.hostname}`);
});
