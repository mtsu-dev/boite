import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';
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
