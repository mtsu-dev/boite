import { afterEach, expect, vi } from 'vitest';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

import { test } from '../../test/fake-client';
import { QUESTION_TEXT } from '../fake-client/conversation';
import { PUSH_HOME_STORAGE_KEY, setPushHomeClient } from '../notify';
import { strings } from '../strings';
import { setLocaleSetting } from '../i18n.svelte';
import { showDeviceNotices } from './layout.svelte';

afterEach(async () => {
  await setLocaleSetting('en');
  setPushHomeClient(null);
  showDeviceNotices(null);
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  invoke.mockReset();
  localStorage.clear();
});

test('a kind turned off while one machine is shown is off on every machine, and the next click turns it back on', async ({ ready }) => {
  localStorage.clear();
  const a = await ready();
  const b = await ready();
  a.store.setNotificationKind('finished', false);
  expect(a.store.notificationKinds).not.toContain('finished');
  expect(b.store.notificationKinds).not.toContain('finished');
  b.store.setNotificationKind('finished', true);
  expect(a.store.notificationKinds).toContain('finished');
});

test('kinds changed while another machine is shown go to the machine holding the push subscription', async ({ ready }) => {
  localStorage.clear();
  const home = await ready();
  const shown = await ready();
  home.store.endpointUrl = 'https://home.test';
  shown.store.endpointUrl = 'https://shown.test';
  localStorage.setItem('boite.web-push', 'on');
  localStorage.setItem(PUSH_HOME_STORAGE_KEY, 'https://home.test');
  const calls: { on: string; params: unknown }[] = [];
  for (const [name, owned] of [['home', home], ['shown', shown]] as const) {
    const call = owned.store.client!.call.bind(owned.store.client!);
    owned.store.client!.call = (async (method: string, params: unknown) => {
      if (method === 'push.kinds') { calls.push({ on: name, params }); return { ok: true }; }
      return call(method as never, params as never);
    }) as typeof call;
  }
  setPushHomeClient((address) => (address === 'https://home.test' ? home.store.client : null));
  shown.store.setNotificationKind('questions', false);
  expect(calls).toEqual([{ on: 'home', params: { kinds: ['approvals', 'finished', 'errors', 'limits'] } }]);
});

test('a notification for an unopened thread still quotes the reply before a full gallery', async ({ ready }) => {
  localStorage.clear();
  const { store, client } = await ready();
  store.visible = false;
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { invoke: () => undefined };
  invoke.mockResolvedValue(true);
  const call = client.call.bind(client);
  client.call = (async (method: string, params: { threadId: string; limit?: number }) => {
    if (method !== 'threads.get' || params.threadId !== 't-trace') return call(method as never, params as never);
    const thread = await call('threads.get', params);
    const reply = thread.messages.at(-1)!;
    const gallery = Array.from({ length: 16 }, (_, index) => ({
      ...reply, id: 'preview-' + index,
      parts: [{ type: 'artifact' as const, id: 'file-' + index, name: index + '.png', mimeType: 'image/png', bytes: 42 }]
    }));
    reply.parts = [{ type: 'text', text: 'All previews ready.' }];
    return { ...thread, messages: [reply, ...gallery].slice(-(params.limit ?? 17)) };
  }) as typeof call;
  await client.call('turns.start', { threadId: 't-trace', prompt: 'finish' });
  await client.settled();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('notify', expect.objectContaining({ body: 'All previews ready.' })));
});

test('a machine in the background that finds no way to show a toast turns the switch off on the machine shown, and says so there', async ({ ready }) => {
  localStorage.clear();
  const away = await ready();
  const shown = await ready();
  away.store.visible = false;
  showDeviceNotices(() => shown.store);
  // A Linux desktop shell without notify-send.
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { invoke: () => undefined };
  invoke.mockImplementation(async (command) => {
    if (command === 'notify') throw new Error('"notify-send" could not start');
    return command === 'notify_supported' ? false : undefined;
  });
  expect(shown.store.notifications).toBe(true);
  // A turn finishes on the machine not shown: its toast is the one that finds no way out.
  await away.client.call('turns.start', { threadId: 't-trace', prompt: 'finish' });
  await away.client.settled();
  await vi.waitFor(() => expect(shown.store.notifications).toBe(false));
  expect(away.store.notifications).toBe(false);
  expect(shown.store.error).toBe(strings.settings.notificationsUnavailable);
  // Said once: the card clears itself rather than covering every page until closed.
  expect(shown.store.errorSeverity).toBe('minor');
  expect(away.store.error).toBeNull();
});

test('a refused notification permission is a notice about the device, in the language the app speaks now', async ({ ready }) => {
  localStorage.clear();
  const shown = await ready();
  showDeviceNotices(() => shown.store);
  // A browser that blocked notifications for this site.
  vi.stubGlobal('Notification', { permission: 'denied', requestPermission: async () => 'denied' });
  try {
    await shown.store.setNotifications(true);
  } finally {
    vi.unstubAllGlobals();
  }
  expect(shown.store.error).toBe(strings.settings.notificationsDenied);
  // Machines and updates leaves it to the toast: it says nothing about the machine.
  expect(shown.store.errorDevice).toBe(true);
  const english = shown.store.error;
  await setLocaleSetting('fr');
  expect(shown.store.error).toBe(strings.settings.notificationsDenied);
  expect(shown.store.error).not.toBe(english);
  shown.store.error = 'the core stopped';
  expect(shown.store.errorDevice).toBe(false);
});

test('a request of a conversation this page has not open raises one notice, and none once it is answered', async ({ ready }) => {
  localStorage.clear();
  const { store, client } = await ready();
  await store.open('t-scheduler');
  store.visible = false;
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { invoke: () => undefined };
  invoke.mockResolvedValue(true);
  const notices = (body: string) => invoke.mock.calls.filter(([command, args]) => command === 'notify' && args?.threadId === 't-trace' && args.body === body).length;
  const permission = () => store.pendingPermissions.find(row => row.threadId === 't-trace');
  const question = () => store.pendingQuestions.find(row => row.threadId === 't-trace');

  await client.call('turns.start', { threadId: 't-trace', prompt: '[permission]' });
  await vi.waitFor(() => expect(notices('Write a file inside the working directory')).toBe(1));
  // The row changes again beside the open request: nothing new is asked.
  await client.call('threads.update', { threadId: 't-trace', title: 'Renamed' });
  await client.call('permissions.answer', { requestId: permission()!.id, decision: 'allow' });
  await vi.waitFor(() => expect(permission()).toBeUndefined());
  await client.settled();
  expect(notices('Write a file inside the working directory')).toBe(1);

  // A kind that is off stays silent, though the request is known here.
  store.setNotificationKind('questions', false);
  await client.call('turns.start', { threadId: 't-trace', prompt: 'a question' });
  await vi.waitFor(() => expect(question()).toBeDefined());
  expect(notices(question()!.text)).toBe(0);

  // One that is answered before this page has read it is no news any more.
  store.setNotificationKind('questions', true);
  await client.call('questions.answer', { threadId: 't-trace', questionId: question()!.id, optionIds: [], text: 'Yes' });
  await client.settled();
  const call = client.call.bind(client);
  let release = (): void => {};
  const gate = new Promise<void>(resolve => { release = resolve; });
  client.call = (async (method: string, params: { threadId?: string }) => {
    const answer = await call(method as never, params as never);
    if (method === 'questions.list' && params.threadId === 't-trace') await gate;
    return answer;
  }) as typeof call;
  await client.call('turns.start', { threadId: 't-trace', prompt: 'a question' });
  let asked: string | undefined;
  await vi.waitFor(async () => expect(asked = (await call('questions.list', { threadId: 't-trace' }))[0]?.id).toBeDefined());
  await client.call('questions.answer', { threadId: 't-trace', questionId: asked!, optionIds: [], text: 'Yes' });
  await client.settled();
  const before = invoke.mock.calls.length;
  release();
  // The notice of the finished turn waits for that reading, and is the only one.
  await vi.waitFor(() => expect(invoke.mock.calls.length).toBeGreaterThan(before));
  expect(question()).toBeUndefined();
  expect(notices(QUESTION_TEXT)).toBe(0);
});
