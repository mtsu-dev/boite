import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { SENDING_PREFIX, sentPrompt } from '../lib/composer-queue';
import { DRAFT_STASH_KEY } from '../lib/prefs';
import { strings } from '../lib/strings';
import ComposerAttachments from './ComposerAttachments.svelte';
import UserMessage from './UserMessage.svelte';
import { reactive } from '../test/reactive.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

test('a prompt a plugin sent in the owner\'s name says which plugin, and the owner\'s own says nothing', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store(); store.attach(client);
  try {
    await store.connect(); await store.open('t-trace');
    const message: Message = {
      id: 'm-plugin', threadId: 't-trace', turnId: 'turn-plugin', role: 'user', state: 'complete', createdAt: Date.now(),
      parts: [{ type: 'text', text: 'Write the standup', byPlugin: { pluginId: 'standup', pluginName: 'Standup' } }],
    };
    mounted = mount(UserMessage, { target: document.body, props: { store, message, turn: undefined, accepted: true, responded: true } });
    flushSync();
    const marker = document.querySelector<HTMLElement>('[data-testid=by-plugin]');
    expect(marker?.textContent).toBe('By plugin Standup');
    expect(marker?.title).toBe('standup');
    expect(document.querySelector('[data-testid=text-part]')?.textContent).toBe('Write the standup');

    await unmount(mounted);
    mounted = mount(UserMessage, { target: document.body, props: { store, message: { ...message, parts: [{ type: 'text', text: 'Mine' }] }, turn: undefined, accepted: true, responded: true } });
    flushSync();
    expect(document.querySelector('[data-testid=by-plugin]')).toBeNull();
  } finally {
    client.close();
  }
});

test('a prompt that a script sent says so, and one from an app says nothing', async () => {
  for (const [client, said] of [['script', strings.chat.promptFromScript], ['pwa', undefined]] as const) {
    const message: Message = {
      id: 'm-script', threadId: 't-trace', turnId: 'turn-script', role: 'user', state: 'complete', createdAt: 0,
      parts: [{ type: 'text', text: 'Write the standup', sentFrom: { client, device: null } }],
    };
    mounted = mount(UserMessage, { target: document.body, props: { store: new Store(), message, turn: undefined, accepted: true, responded: true } });
    flushSync();
    expect(document.querySelector('[data-testid=by-script]')?.textContent).toBe(said);
    expect(document.querySelector('[data-testid=text-part]')?.textContent).toBe('Write the standup');
    await unmount(mounted); mounted = undefined;
  }
});

test('files and pictures that are gone are named, open nothing and do not come back with an edited prompt', () => {
  const message: Message = {
    id: 'm-gone', threadId: 't-trace', turnId: 'turn-gone', role: 'user', state: 'complete', createdAt: 0,
    parts: [
      { type: 'text', text: 'Look' },
      { type: 'image', mimeType: 'image/png', data: '', alt: 'pic.png', gone: true },
      { type: 'file', mimeType: 'video/mp4', data: '', name: 'clip.mp4', gone: true }
    ],
  };
  mounted = mount(UserMessage, { target: document.body, props: { store: new Store(), message, turn: undefined, accepted: true, responded: true } });
  flushSync();
  expect(document.querySelector('[data-testid=gone-file]')?.textContent).toMatch(new RegExp(`clip.mp4.*${strings.chat.gone.file}`, 's'));
  expect(document.querySelector<HTMLElement>('[data-testid=image-gone]')?.title).toBe(`pic.png · ${strings.chat.gone.picture}`);
  expect(document.querySelector('[data-testid=image-open], [data-testid=file-part]')).toBeNull();
  expect(sentPrompt(message)).toMatchObject({ text: 'Look', attachments: [] });
});

test('a picture shows no name under it, only in its tooltip', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store(); store.attach(client);
  try {
    await store.connect(); await store.open('t-trace');
    const message: Message = {
      id: 'm-pictures', threadId: 't-trace', turnId: 'turn-pictures', role: 'user', state: 'complete', createdAt: Date.now(),
      parts: [
        { type: 'text', text: '' },
        { type: 'image', mimeType: 'image/png', data: '', alt: 'pic2.png', dataDeferred: true },
        { type: 'image', mimeType: 'image/png', data: '', alt: null, dataDeferred: true }
      ],
    };
    mounted = mount(UserMessage, { target: document.body, props: { store, message, turn: undefined, accepted: true, responded: true } });
    flushSync();
    const tiles = [...document.querySelectorAll<HTMLElement>('[data-testid=image-open]')];
    expect(tiles.map(tile => tile.textContent?.trim())).toEqual(['', '']);
    expect(tiles.map(tile => tile.title)).toEqual(['pic2.png', strings.chat.imagePart]);
  } finally {
    client.close();
  }
});

test('a lone picture needs no layout read and stays accessible after a gallery shrinks', () => {
  const store = new Store();
  const picture = { type: 'image', mimeType: 'image/png', data: 'AQ==', alt: null } as const;
  const message = reactive<Message>({
    id: 'm-pictures', threadId: 't-pictures', turnId: 'turn-pictures', role: 'user', state: 'complete',
    createdAt: Date.now(), parts: [picture]
  });
  const reads = vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(function (this: HTMLElement) {
    return this.previousElementSibling ? 100 : 0;
  });
  try {
    mounted = mount(UserMessage, { target: document.body, props: { store, message, turn: undefined, accepted: true, responded: true } });
    flushSync();
    const tile = () => document.querySelector<HTMLElement>('[data-testid=image-open]')!;
    const more = () => document.querySelector('[data-testid=message-images-more]');
    expect(reads.mock.contexts).not.toContain(tile());
    message.parts.push({ ...picture });
    flushSync();
    expect(more()?.textContent).toBe('+2');
    expect(tile().inert).toBe(true);
    reads.mockClear();
    message.parts.pop();
    flushSync();
    expect(more()).toBeNull();
    expect(tile().inert).toBe(false);
    expect(reads.mock.contexts).not.toContain(tile());
  } finally {
    reads.mockRestore();
  }
});

test('copy keeps both the typed prompt and its design feedback', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store(); store.attach(client);
  const writeText = vi.fn().mockResolvedValue(undefined);
  const original = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
  try {
    await store.connect(); await store.open('t-trace');
    const message: Message = {
      id: 'm-pin', threadId: 't-trace', turnId: 'turn-pin', role: 'user', state: 'complete', createdAt: Date.now(),
      parts: [{ type: 'text', text: 'Review this with context', displayText: 'Review this', previewReferences: [{
        id: 'pin', url: 'about:srcdoc', selector: '', text: 'Move up', bounds: { x: 2, y: 1, width: 0, height: 0 },
        design: { slug: 'site', frameId: 'home', frameTitle: 'Home', pinId: 'pin' },
      }] }],
    };
    mounted = mount(UserMessage, { target: document.body, props: { store, message, turn: undefined, accepted: true, responded: true } });
    flushSync();
    const chip = document.querySelector<HTMLButtonElement>('[data-testid=design-pin-part]')!;
    expect(chip.disabled).toBe(true);
    document.querySelector<HTMLButtonElement>('[data-testid=message-copy]')!.click();
    expect(writeText).toHaveBeenCalledWith('Review this\n\n#1 Home: Move up');
  } finally {
    if (original) Object.defineProperty(navigator, 'clipboard', original);
    else Reflect.deleteProperty(navigator, 'clipboard');
    client.close();
  }
});

test('a sent voice note keeps its length after reload and fetches deferred audio only on play', async () => {
  const store = new Store();
  const read = vi.spyOn(store, 'loadMessageAttachment').mockResolvedValue('AQ==');
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  vi.stubGlobal('URL', class extends URL { static override createObjectURL = () => 'blob:note'; static override revokeObjectURL = vi.fn(); });
  try {
    const message: Message = {
      id: 'm-voice', threadId: 't-audio', turnId: 'turn-audio', role: 'user', state: 'complete', createdAt: Date.now(),
      parts: [{ type: 'text', text: 'Listen' }, { type: 'file', name: 'voice-note-123-8700.m4a', mimeType: 'audio/mp4', data: '', dataDeferred: true }],
    };
    mounted = mount(UserMessage, { target: document.body, props: { store, message, turn: undefined, accepted: true, responded: true } });
    flushSync();
    const button = document.querySelector<HTMLButtonElement>('[data-testid=voice-note-play]');
    expect(button?.textContent).toContain('0:09');
    expect(read).not.toHaveBeenCalled();
    button!.click();
    await vi.waitFor(() => expect(play).toHaveBeenCalledOnce());
    expect(read).toHaveBeenCalledWith('t-audio', 'm-voice', 1);
    expect(document.querySelector('audio')!.src).toBe('blob:note');
  } finally {
    if (mounted) await unmount(mounted);
    mounted = undefined;
    play.mockRestore(); pause.mockRestore(); vi.unstubAllGlobals();
  }
});

test('a photo on its way to the machine says how much of it is there, in the box and in the message, until it is', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store(); store.attach(client);
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  const call = client.call.bind(client);
  let sent: ((sent: number, total: number) => void) | undefined;
  let arrive = (): void => undefined;
  vi.spyOn(client, 'call').mockImplementation((method, params, options) => {
    if (method !== 'attachments.upload') return call(method, params as never, options);
    sent = options?.onSent;
    return new Promise<void>((resolve) => { arrive = resolve; }).then(() => call(method, params as never)) as never;
  });
  try {
    await store.connect(); store.startDraft('p-boite', { fresh: true });
    const data = btoa('x'.repeat(200 * 1024));
    const photo = { kind: 'image' as const, name: 'photo.png', mimeType: 'image/png' as const, data };
    store.composerStates[DRAFT_STASH_KEY]!.attachments = [photo];
    flushSync();
    await vi.waitFor(() => expect(sent).toBeDefined());
    const message: Message = {
      id: `${SENDING_PREFIX}one`, threadId: 't-trace', turnId: `${SENDING_PREFIX}one`, role: 'user', state: 'complete', createdAt: Date.now(),
      parts: [{ type: 'text', text: 'Look' }, { type: 'image', mimeType: 'image/png', data, alt: 'photo.png' }],
    };
    mounted = mount(UserMessage, { target: document.body, props: { store, message, turn: undefined, accepted: false, responded: false } });
    const box = mount(ComposerAttachments, { target: document.body, props: { store, attachments: [photo], onremove: () => undefined, onfocus: () => undefined } });
    const bars = () => { flushSync(); return [...document.querySelectorAll<HTMLProgressElement>('[data-testid=upload-progress]')]; };
    expect(bars()).toEqual([]);
    sent!(1, 4);
    expect(bars().map(bar => [bar.value / bar.max, bar.getAttribute('aria-valuetext')])).toEqual([[0.25, '50 kB / 200 kB'], [0.25, '50 kB / 200 kB']]);
    expect(document.querySelector('[data-testid=image-open]')?.textContent?.trim()).toBe('50 kB / 200 kB');
    arrive();
    await vi.waitFor(() => expect(bars()).toEqual([]));
    await unmount(box);
  } finally {
    client.close(); vi.restoreAllMocks();
  }
});
