import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
const focus = vi.hoisted(() => ({ tell: (_focused: boolean) => {} }));
vi.mock('./attention', () => ({ watchShellFocus: (tell: (focused: boolean) => void) => { focus.tell = tell; return () => { focus.tell = () => {}; }; } }));
import { setDropped } from './endpoint-dropped';
import { isChoice, keepChoicesFile, writeChoices, writeChoicesBeforeEnd } from './choices-file';

beforeEach(() => {
  window.localStorage.clear();
  invoke.mockReset();
  invoke.mockResolvedValue(undefined);
});

afterEach(() => {
  vi.useRealTimers();
  window.localStorage.clear();
});

const sent = () => invoke.mock.calls.map(([command, args]) => [command, args.choices]);

test('the copy has the choices, never what opens a machine nor a cache', async () => {
  window.localStorage.setItem('boite.theme', 'light');
  window.localStorage.setItem('boite.unsent.v1:["local","here","/data"]', '{"t1":"not sent"}');
  window.localStorage.setItem('boite:file-draft:v1:a', 'text \ud83d');
  window.localStorage.setItem('boite:terminal-layout:/data:t1', '{"open":true}');
  window.localStorage.setItem('boite.envs', JSON.stringify([{ url: 'https://far', label: 'Far', named: true, token: 'secret', signs: 'secret', paired: true, coreId: 'c' }]));
  window.localStorage.setItem('boite.core', '{"url":"https://far","token":"secret"}');
  window.localStorage.setItem('boite.device', 'secret');
  window.localStorage.setItem('boite.models.v1:x', '[]');
  await writeChoices();
  expect(sent()).toEqual([['remember_choices', {
    'boite.core': '{"url":"https://far"}', 'boite.envs': '[{"url":"https://far","label":"Far","named":true,"coreId":"c"}]',
    'boite.theme': 'light', 'boite.unsent.v1:["local","here","/data"]': '{"t1":"not sent"}', 'boite:file-draft:v1:a': 'text \ufffd',
    'boite:terminal-layout:/data:t1': '{"open":true}'
  }]]);
});

test('a machine that its group removed is not in the copy', async () => {
  const machines = ['https://far', 'https://gone'].map((url) => ({ url, label: url }));
  window.localStorage.setItem('boite.envs', JSON.stringify(machines));
  window.localStorage.setItem('boite.core', JSON.stringify(machines[1]));
  setDropped('https://gone', 3);
  await writeChoices();
  expect(sent()).toEqual([['remember_choices', { 'boite.envs': JSON.stringify(machines.slice(0, 1)) }]]);
});

test('written when the person leaves, only after a change, and again after a refusal', async () => {
  vi.useFakeTimers();
  const stop = keepChoicesFile();
  window.localStorage.setItem('boite.zoom', '1.1');
  await vi.advanceTimersByTimeAsync(20_000);
  expect(sent()).toEqual([['remember_choices', { 'boite.zoom': '1.1' }]]);
  window.dispatchEvent(new Event('blur'));
  await vi.advanceTimersByTimeAsync(0);
  expect(invoke).toHaveBeenCalledTimes(1);

  invoke.mockRejectedValueOnce(new Error('disk full'));
  window.localStorage.setItem('boite.zoom', '1.2');
  window.dispatchEvent(new Event('blur'));
  await vi.advanceTimersByTimeAsync(0);
  window.dispatchEvent(new Event('blur'));
  await vi.advanceTimersByTimeAsync(0);
  expect(sent().slice(1)).toEqual([['remember_choices', { 'boite.zoom': '1.2' }], ['remember_choices', { 'boite.zoom': '1.2' }]]);

  window.localStorage.setItem('boite.zoom', '1.25');
  focus.tell(true);
  focus.tell(false);
  await vi.advanceTimersByTimeAsync(0);
  expect(sent().slice(3)).toEqual([['remember_choices', { 'boite.zoom': '1.25' }]]);

  stop();
  window.localStorage.setItem('boite.zoom', '1.3');
  window.dispatchEvent(new Event('blur'));
  await vi.advanceTimersByTimeAsync(60_000);
  expect(invoke).toHaveBeenCalledTimes(4);
});

test('a disk that never answers holds neither the end of the app nor an update', async () => {
  vi.useFakeTimers();
  window.localStorage.setItem('boite.zoom', '1.4');
  invoke.mockReturnValue(new Promise(() => {}));
  let ended = false;
  void writeChoicesBeforeEnd().then(() => { ended = true; });
  await vi.advanceTimersByTimeAsync(1_900);
  expect(ended).toBe(false);
  await vi.advanceTimersByTimeAsync(200);
  expect(ended).toBe(true);
});

/** Stays in the page: this device's key, what the group says again, caches, what only a phone or a browser uses, retired keys, names of events and messages. */
const LEFT = [
  'boite.device', 'boite.main', 'boite.group.addresses', 'boite.group.dropped', 'boite.group-migration.v1',
  'boite.web-push', 'boite.web-push.home', 'boite.models.v1:', 'boite.pull-requests.v1:', 'boite.quotas',
  'boite.open-thread', 'boite.open-limits', 'boite.member-seen', 'boite.agent-links.unlinked', 'boite.app-update-nightly-consent',
  'boite.experiments.build', 'boite.experiments.desktop', 'boite.settings-sync', 'boite.settings.v2', 'boite.update-notified.',
  'boite.app-update-channel', 'boite.app-update-moved-to-release', 'boite.phonePlace', 'boite.notifications.phone',
  'boite.cache-conversations', 'boite:startup-list', 'boite:ready', 'boite:quit-requested', 'boite:plugin-ui:loading',
  // Folded is how each begins, and one press unfolds it.
  'boite.mochis.open'
];

test('every key of the interface is a choice or is left on purpose', () => {
  const unknown = new Set<string>();
  for (const name of readdirSync('src', { recursive: true, encoding: 'utf8' })) {
    if (!(name.endsWith('.ts') || name.endsWith('.svelte')) || name.endsWith('.test.ts')) continue;
    for (const [, key] of readFileSync(join('src', name), 'utf8').matchAll(/['"`](boite[.:][A-Za-z][\w.:-]*)/g)) {
      // The name of a family may be written without what ends it.
      if (!isChoice(key!) && !isChoice(key + ':') && !LEFT.includes(key!)) unknown.add(key!);
    }
  }
  expect([...unknown], 'add a new key to choices-file.ts, or to LEFT with its reason').toEqual([]);
});
