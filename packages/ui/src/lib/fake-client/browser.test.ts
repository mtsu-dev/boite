import { afterEach, expect, test, vi } from 'vitest';
import type { RemoteBrowserFrame, RpcEvents } from '@boite/contracts';
import { FakeClient } from '../fake-client';

afterEach(() => { vi.useRealTimers(); });

test('the agent opens, drives and closes its tabs; subscribed viewers hear each change and watch any tab', async () => {
  const client = new FakeClient({ delayMs: 0 }), threadId = 't-trace';
  const changes: RpcEvents['browser.remoteChanged'][] = [];
  client.on('browser.remoteChanged', event => changes.push(event));
  try {
    await client.connect();
    await expect(client.call('browser.remoteStatus', { threadId })).rejects.toThrow('subscribe');
    await client.call('threads.subscribe', { threadId });
    expect(await client.call('browser.remoteStatus', { threadId })).toEqual({ live: false, tabs: [], available: true });
    await expect(client.call('browser.remoteFrame', { threadId })).rejects.toThrow('no browser tab');
    await expect(client.call('browser.command', { threadId, action: { kind: 'open', url: 'file:///private' } })).rejects.toThrow('HTTP');
    await expect(client.call('browser.command', { threadId, tabId: 'main', action: { kind: 'snapshot' } })).rejects.toThrow('tabId');
    await expect(client.call('browser.command', { threadId, action: { kind: 'snapshot' } })).rejects.toThrow('browser open');

    const docs = await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/docs' } });
    const shop = await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://shop.example/' } });
    expect(changes.map(change => change.tabs.map(tab => [tab.url, tab.active]))).toEqual([
      [['https://example.com/docs', true]],
      [['https://example.com/docs', false], ['https://shop.example/', true]],
    ]);
    vi.useFakeTimers({ toFake: ['Date'] });
    // The active tab without a tabId, any tab with one.
    expect((await client.call('browser.remoteFrame', { threadId, maxWidth: 780, quality: 40 })).tabId).toBe(shop.tabId);
    vi.setSystemTime(Date.now() + 230);
    const frame = await client.call('browser.remoteFrame', { threadId, tabId: docs.tabId }) as RemoteBrowserFrame;
    expect(frame).toMatchObject({ tabId: docs.tabId, url: 'https://example.com/docs', width: 1280, height: 800 });
    await expect(client.call('browser.remoteFrame', { threadId })).rejects.toThrow('wait before');
    // A viewer naming the frame it shows hears that the page did not change.
    vi.setSystemTime(Date.now() + 230);
    expect(await client.call('browser.remoteFrame', { threadId, tabId: docs.tabId, after: frame.id })).toMatchObject({ unchanged: true, id: frame.id, tabId: docs.tabId });
    await expect(client.call('browser.remoteFrame', { threadId, maxWidth: 99 })).rejects.toThrow('maxWidth');

    await client.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'tap', x: 0.5, y: 0.2, width: frame.width, height: frame.height } });
    await client.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'text', text: 'Bonjour' } });
    expect((await client.call('browser.command', { threadId, tabId: docs.tabId, action: { kind: 'snapshot' } })).value).toMatchObject({ text: expect.stringContaining('- text: Taps: 1\n- textbox [ref=e2]: "Bonjour"') });
    await expect(client.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'tap', x: 0.5, y: 0.2, width: 10, height: 10 } })).rejects.toThrow('viewport changed');
    // A page that moves retires the frames taken of it.
    await client.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'viewport', width: 393, height: 700 } });
    await expect(client.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'key', key: 'Enter' } })).rejects.toThrow('page changed');

    // A named tab is the one that open moves, or nothing does.
    const open = { kind: 'open', url: 'https://example.com/named', reuse: true } as const;
    expect(await client.call('browser.command', { threadId, tabId: docs.tabId, action: open })).toMatchObject({ tabId: docs.tabId, url: open.url });
    await expect(client.call('browser.command', { threadId, tabId: 'browser:nowhere', action: open })).rejects.toThrow('no browser tab browser:nowhere');
    await expect(client.call('browser.command', { threadId, tabId: docs.tabId, action: { ...open, reuse: false } })).rejects.toThrow('has no name yet');
    await expect(client.call('browser.command', { threadId, tabId: docs.tabId, action: { ...open, profile: 'private' } })).rejects.toThrow('is in profile default, not private');
    expect(changes.at(-1)!.tabs.map(tab => [tab.url, tab.active])).toEqual([[open.url, true], ['https://shop.example/', false]]);

    await client.call('browser.command', { threadId, tabId: shop.tabId, action: { kind: 'close' } });
    expect(await client.call('browser.remoteStatus', { threadId })).toMatchObject({ live: true, tabs: [{ tabId: docs.tabId, active: true }] });
    await expect(client.call('browser.remoteFrame', { threadId, tabId: shop.tabId })).rejects.toThrow('closed');
    // agent-browser's open drives the current tab instead of adding one.
    expect((await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/next', reuse: true } })).tabId).toBe(docs.tabId);
    await client.call('browser.command', { threadId, action: { kind: 'close' } });
    expect(changes.at(-1)).toEqual({ threadId, live: false, tabs: [] });
  } finally { client.close(); }
});

test('archiving the conversation closes its agent browser', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const changes: RpcEvents['browser.remoteChanged'][] = [];
  client.on('browser.remoteChanged', event => changes.push(event));
  try {
    await client.connect();
    const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
    await client.call('threads.subscribe', { threadId: thread.id });
    await client.call('browser.command', { threadId: thread.id, action: { kind: 'open', url: 'https://example.com/' } });
    await client.call('threads.archive', { threadId: thread.id });
    expect(changes.at(-1)).toEqual({ threadId: thread.id, live: false, tabs: [] });
    await expect(client.call('browser.command', { threadId: thread.id, action: { kind: 'status' } })).rejects.toThrow('active conversation');
  } finally { client.close(); }
});

test('back and forward follow the tab position when a page was visited twice', async () => {
  const client = new FakeClient({ delayMs: 0 }), threadId = 't-trace';
  try {
    await client.connect();
    await client.call('threads.subscribe', { threadId });
    await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://a.example/' } });
    await client.call('browser.command', { threadId, action: { kind: 'navigate', url: 'https://b.example/' } });
    await client.call('browser.command', { threadId, action: { kind: 'navigate', url: 'https://a.example/' } });
    vi.useFakeTimers({ toFake: ['Date'] });
    const step = async (direction: 'back' | 'forward') => {
      vi.setSystemTime(Date.now() + 230);
      const frame = await client.call('browser.remoteFrame', { threadId });
      await client.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'history', direction } });
      return (await client.call('browser.remoteStatus', { threadId })).tabs[0]!.url;
    };
    expect(await step('back')).toBe('https://b.example/');
    expect(await step('back')).toBe('https://a.example/');
    expect(await step('forward')).toBe('https://b.example/');
  } finally { client.close(); }
});

test('a profile copied in is listed and opens by name, as on the core; a taken name gets a number', async () => {
  const client = new FakeClient({ delayMs: 0 }), threadId = 't-trace';
  const cookies = [{ name: 'sid', value: '1', domain: 'example.com', path: '/' }];
  try {
    await client.connect();
    await expect(client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/', profile: 'Work' } })).rejects.toThrow('no browser profile');
    expect(await client.call('browser.importCookies', { profile: { id: 'p-work', name: 'Work' }, cookies })).toEqual({ imported: 1, profile: 'p-work' });
    await client.call('browser.importCookies', { profile: { id: 'p-other', name: 'work' }, cookies });
    const listed = (await client.call('browser.command', { threadId, action: { kind: 'profiles' } })).value as { profiles: Array<{ id: string; name: string }> };
    expect(listed.profiles.map(profile => [profile.id, profile.name])).toEqual([['default', 'Default'], ['p-work', 'Work'], ['p-other', 'work 2'], ['private', 'Private']]);
    expect((await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/', profile: 'WORK' } })).profile).toBe('p-work');
    // An agent adds one for a second account; a listed name answers that profile, as on the core.
    expect((await client.call('browser.command', { threadId, action: { kind: 'profile-add', name: 'work 2' } })).value).toEqual({ id: 'p-other', name: 'work 2', created: false });
    const added = (await client.call('browser.command', { threadId, action: { kind: 'profile-add', name: ' Compte B ' } })).value as { id: string; name: string; created: boolean };
    expect(added).toEqual({ id: expect.stringMatching(/^p-[0-9a-f]{12}$/), name: 'Compte B', created: true });
    expect((await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/', profile: 'compte b' } })).profile).toBe(added.id);
  } finally { client.close(); }
});

test('a stream pushes the page then its frames, one per acknowledgement, keeps the page good for input and ends with the tab', async () => {
  const client = new FakeClient({ delayMs: 0 }), threadId = 't-trace';
  try {
    expect((await client.connect()).features?.browserStream).toBe(true);
    await client.call('threads.subscribe', { threadId });
    await expect(client.call('browser.remoteStream', { threadId })).rejects.toThrow('no browser tab');
    const tabId = (await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/docs' } })).tabId!;
    await expect(client.call('browser.remoteStream', { threadId, maxWidth: 10 })).rejects.toThrow('maxWidth');
    const answer = await client.call('browser.remoteStream', { threadId, tabId });
    if (!('path' in answer)) throw new Error('the demo core pushes every tab');
    expect(answer.path).toMatch(/^\/browser-stream\/[A-Za-z0-9_-]+$/);
    const socket = client.frames(answer.path), pages: RemoteBrowserFrame['id'][] = [], closes: number[] = [];
    let pictures = 0;
    socket.onmessage = (data) => { if (typeof data === 'string') pages.push((JSON.parse(data) as { page: { id: string } }).page.id); else pictures++; };
    socket.onclose = (code) => closes.push(code);
    const wait = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
    await wait(20);
    expect([pages.length, pictures]).toEqual([1, 1]);
    // Nothing more leaves before the acknowledgement, however much the page moves.
    await client.call('browser.remoteInput', { threadId, frameId: pages[0]!, input: { kind: 'scroll', x: 0, y: 300 } });
    await wait(120);
    expect(pictures).toBe(1);
    socket.send(JSON.stringify({ type: 'ack' }));
    await wait(120);
    expect([pages.length, pictures]).toEqual([1, 2]);
    socket.send(JSON.stringify({ type: 'ack' }));
    // A ticket opens one socket.
    const again = client.frames(answer.path), refused: number[] = [];
    again.onclose = (code) => refused.push(code);
    await wait(20);
    expect(refused).toEqual([1008]);
    await client.call('browser.command', { threadId, tabId, action: { kind: 'close' } });
    await wait(120);
    expect(closes).toEqual([4404]);
  } finally { client.close(); }
});

test('a core from before the stream does not announce it and still answers frames', async () => {
  const client = new FakeClient({ delayMs: 0, missing: ['browser.remoteStream'] }), threadId = 't-trace';
  try {
    expect((await client.connect()).features?.browserStream).toBe(false);
    await client.call('threads.subscribe', { threadId });
    const tabId = (await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/docs' } })).tabId!;
    await expect(client.call('browser.remoteStream', { threadId, tabId })).rejects.toThrow();
    const frame = await client.call('browser.remoteFrame', { threadId, tabId });
    expect('base64' in frame && frame.base64.length > 0).toBe(true);
  } finally { client.close(); }
});
test('the agent clicks as in the core: right and middle clicks tap nothing, a double click taps twice, back and forward move through history', async () => {
  const client = new FakeClient({ delayMs: 0 }), threadId = 't-trace';
  try {
    await client.connect();
    await client.call('threads.subscribe', { threadId });
    await client.call('browser.command', { threadId, action: { kind: 'open', url: 'https://example.com/docs' } });
    await client.call('browser.command', { threadId, action: { kind: 'navigate', url: 'https://example.com/shop' } });
    const taps = async () => /Taps: (\d+)/.exec(String(((await client.call('browser.command', { threadId, action: { kind: 'snapshot' } })).value as { text: string }).text))?.[1];
    for (const button of ['right', 'middle'] as const) await client.call('browser.command', { threadId, action: { kind: 'click', selector: '@e2', button } });
    expect(await taps()).toBe('0');
    await client.call('browser.command', { threadId, action: { kind: 'click', selector: '@e2', count: 2, modifiers: ['shift'] } });
    expect(await taps()).toBe('2');
    await client.call('browser.command', { threadId, action: { kind: 'click', selector: '@e2' } });
    expect(await taps()).toBe('3');
    await client.call('browser.command', { threadId, action: { kind: 'click', selector: '@e2', button: 'back' } });
    expect((await client.call('browser.command', { threadId, action: { kind: 'snapshot' } })).url).toBe('https://example.com/docs');
    await client.call('browser.command', { threadId, action: { kind: 'click', selector: '@e2', button: 'forward' } });
    expect((await client.call('browser.command', { threadId, action: { kind: 'snapshot' } })).url).toBe('https://example.com/shop');
  } finally { client.close(); }
});
