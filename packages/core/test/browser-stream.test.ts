import { expect } from 'bun:test';
import { BrowserStreamClose, groupRelayUrl, type RemoteBrowserFrame, type RemoteBrowserInput, type RemoteStreamMessage, type RemoteStreamPage } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';
import { createBrowserFixture, jpegSize, seen } from './browser/fixture.ts';
import { renderScale } from '../src/browser/chromium.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real, url, evaluate } = browserFixture;

/** A viewer's socket: the pages and pictures it was sent, acknowledged as a viewer does unless `hold`. */
function watch(address: string, hold = false) {
  const socket = new WebSocket(address.replace(/^http/, 'ws'));
  socket.binaryType = 'arraybuffer';
  const pages: RemoteStreamPage[] = [], pictures: { jpeg: Buffer; page: RemoteStreamPage | undefined; at: number }[] = [];
  let closed: number | undefined, held = hold;
  socket.onmessage = ({ data }) => {
    if (typeof data === 'string') { const message = JSON.parse(data) as RemoteStreamMessage; if (message.type === 'page') pages.push(message.page); return; }
    pictures.push({ jpeg: Buffer.from(data as ArrayBuffer), page: pages.at(-1), at: Date.now() });
    if (!held) socket.send(JSON.stringify({ type: 'ack' }));
  };
  socket.onclose = ({ code }) => { closed = code; };
  socket.onerror = () => { closed ??= 0; };
  return {
    socket, pages, pictures,
    get closed() { return closed; },
    release() { held = false; socket.send(JSON.stringify({ type: 'ack' })); },
    size(maxWidth: number) { socket.send(JSON.stringify({ type: 'size', maxWidth })); },
  };
}
const size = (jpeg: Buffer) => jpegSize(jpeg.toString('base64'));

real('a viewer is pushed the page then its pictures on a socket of its own, at the size it shows, and its input names the page however long it rests', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  expect(await thrown(owner.call('browser.remoteStream', { threadId, tabId }))).toThrow('subscribe');
  await owner.call('threads.subscribe', { threadId });
  expect(await thrown(owner.call('browser.remoteStream', { threadId, tabId, maxWidth: 99 }))).toThrow('maxWidth');
  expect(await thrown(owner.call('browser.remoteStream', { threadId, tabId: 'browser:none' }))).toThrow();
  // On a GPU the page is drawn at twice its CSS size, in software at its size: a viewer on a dense screen is sent every pixel of it.
  expect(await evaluate('devicePixelRatio', tabId)).toBe(renderScale());
  const css = await evaluate('[innerWidth, innerHeight]', tabId) as [number, number];

  const answer = await owner.call('browser.remoteStream', { threadId, tabId, maxWidth: 3840 });
  if (!('path' in answer)) throw new Error('a tab of the core\'s own Chromium is streamed');
  expect(answer.path).toMatch(/^\/browser-stream\/[A-Za-z0-9_-]{32}$/);
  const viewer = watch(harness.url + answer.path);
  await waitFor(() => viewer.pictures.length > 0, 20_000);
  expect(viewer.pages).toHaveLength(1);
  expect(viewer.pages[0]).toMatchObject({ tabId, title: 'Fixture', width: css[0], height: css[1], url: url() });
  expect(viewer.pages[0]).not.toHaveProperty('base64');
  expect(size(viewer.pictures[0]!.jpeg)).toEqual({ width: css[0] * renderScale(), height: css[1] * renderScale() });
  // A ticket opens one socket, and an unknown one none.
  for (const path of [answer.path, '/browser-stream/' + 'a'.repeat(32), '/browser-stream/short']) {
    const again = watch(harness.url + path);
    await waitFor(() => again.closed !== undefined, 10_000);
    expect(again.pictures).toHaveLength(0);
  }

  // A page at rest sends nothing; its page is still the page, long after a pulled frame would have expired.
  await Bun.sleep(5600);
  const resting = viewer.pictures.length;
  const page = viewer.pages[0]!;
  await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'tap', x: 200 / page.width, y: 140 / page.height, width: page.width, height: page.height } });
  for (let i = 0; i < 100 && await evaluate('document.title', tabId) !== 'clicked'; i++) await Bun.sleep(50);
  expect(await evaluate('document.title', tabId)).toBe('clicked');
  // The title changed: the viewer is told the page it sees now, then shown it.
  await waitFor(() => viewer.pages.length === 2 && viewer.pictures.at(-1)!.page === viewer.pages[1], 10_000);
  expect(viewer.pages[1]).toMatchObject({ title: 'clicked' });
  expect(viewer.pictures.length).toBeGreaterThan(resting);
  // Input aimed at the page before remains valid immediately after it is replaced.
  await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'key', key: 'Tab' } });
  await Bun.sleep(5100);
  // The old page expires after five seconds; the page still shown does not.
  expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'key', key: 'Tab' } }))).toThrow('refresh');
  await owner.call('browser.remoteInput', { threadId, frameId: viewer.pages[1]!.id, input: { kind: 'key', key: 'Tab' } });

  // The viewer shows the page smaller: the pictures follow.
  viewer.size(400);
  await waitFor(() => size(viewer.pictures.at(-1)!.jpeg).width === 400, 10_000);

  // A client from before the stream still asks for its frames, beside the stream.
  const old = await harness.connect();
  try {
    await old.call('threads.subscribe', { threadId });
    const frame = await seen(old, { threadId, tabId, maxWidth: 600, quality: 40 });
    expect(jpegSize(frame.base64).width).toBe(600);
    expect(frame.width).toBe(css[0]);
    await old.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'key', key: 'Tab' } });
  } finally { old.close(); }

  // The tab closes, from the panel the viewer just drove it in: so does the stream, saying why.
  await owner.call('browser.command', { threadId, tabId, action: { kind: 'close', manual: true } });
  await waitFor(() => viewer.closed !== undefined, 10_000);
  expect(viewer.closed).toBe(BrowserStreamClose.TabGone);
}, 120_000);

async function closeAnotherTab(tabId: string | undefined) {
  const { harness, owner } = browserFixture;
  // A still taken during a tab switch can restore the old size. Start with the page at rest.
  await Bun.sleep(600);
  const { threadId: other } = await echoThread(harness, owner, 'other');
  const second = await owner.call('browser.command', { threadId: other, action: { kind: 'open', url: url(), manual: true } });
  await owner.call('browser.command', { threadId: other, tabId: second.tabId, action: { kind: 'close' } });
  await evaluate("document.body.style.background = 'aliceblue'", tabId);
}

real('the first picture pulled of a pinned page after a tab closes shows the whole viewport', async () => {
  const { owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await owner.call('threads.subscribe', { threadId });
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'resize', width: 780, height: 1400 } });
  const first = await seen(owner, { threadId, tabId, maxWidth: 390 });
  await closeAnotherTab(tabId);
  // A slow Mac takes more than a second to draw it: the core says that no picture came, or none of the page's size, and a viewer asks again.
  let frame: RemoteBrowserFrame | undefined;
  for (const end = Date.now() + 20_000; !frame;) {
    try { frame = await seen(owner, { threadId, tabId, maxWidth: 390, after: first.id }); }
    catch (error) {
      if (Date.now() > end || !/got unchanged|the page is loading/.test(String(error))) throw error;
      await Bun.sleep(130);
    }
  }
  expect(frame.sizing).toBe('pinned');
  expect(jpegSize(frame.base64)).toEqual({ width: 390, height: 700 });
}, 60_000);

real('a fitted page keeps its picture and tap coordinates when another conversation closes a tab', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await owner.call('threads.subscribe', { threadId });
  const connectViewer = async (maxWidth: number) => {
    const answer = await owner.call('browser.remoteStream', { threadId, tabId, maxWidth });
    if (!('path' in answer)) throw new Error('expected a stream');
    return watch(harness.url + answer.path);
  };
  let viewer = await connectViewer(984);
  // After a tab switch the page is sized again and drawn again: up to 4.3 s on an Intel Mac at twice the suite's load.
  const shown = (predicate: () => boolean) => waitFor(() => {
    if (viewer.closed !== undefined) throw new Error(`the stream closed with ${viewer.closed}`);
    return predicate();
  }, 20_000);
  try {
    const fit = async (width: number, height: number) => {
      await shown(() => viewer.pages.length > 0);
      await owner.call('browser.remoteInput', { threadId, frameId: viewer.pages.at(-1)!.id, input: { kind: 'viewport', width, height, fit: true, follow: true } });
      await shown(() => viewer.pages.at(-1)?.width === width && viewer.pages.at(-1)?.height === height);
    };
    await fit(984, 1458);
    await shown(() => size(viewer.pictures.at(-1)!.jpeg).height === 1458);
    await closeAnotherTab(tabId);
    // Ask for a fresh picture on the live socket without changing the page's size.
    viewer.size(492);
    await shown(() => size(viewer.pictures.at(-1)!.jpeg).width === 492);
    expect(viewer.pages.at(-1)).toMatchObject({ width: 984, height: 1458, sizing: 'fit' });
    expect(size(viewer.pictures.at(-1)!.jpeg)).toEqual({ width: 492, height: 729 });
    expect(viewer.closed).toBeUndefined();
    viewer.socket.close();
    viewer = await connectViewer(984);
    await shown(() => viewer.pictures.length > 0);
    expect(size(viewer.pictures[0]!.jpeg)).toEqual({ width: 984, height: 1458 });
    await evaluate('document.onclick = e => document.title = String(e.clientY)', tabId);
    await owner.call('browser.remoteInput', { threadId, frameId: viewer.pages.at(-1)!.id, input: { kind: 'tap', x: 0.5, y: 0.95, width: 984, height: 1458 } });
    expect(await evaluate('document.title', tabId)).toBe('1385');
    await fit(984, 540);
    await shown(() => size(viewer.pictures.at(-1)!.jpeg).height === 540);
  } finally { viewer.socket.close(); }
}, 60_000);

real('a viewer’s fit is followed, a size someone chose stays, and the stream says which even when the size stays', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await owner.call('threads.subscribe', { threadId });
  const window = await evaluate('[innerWidth, innerHeight]', tabId) as [number, number];
  const answer = await owner.call('browser.remoteStream', { threadId, tabId });
  if (!('path' in answer)) throw new Error('a tab of the core\'s own Chromium is streamed');
  const viewer = watch(harness.url + answer.path);
  try {
    const shown = async (wanted: Partial<RemoteStreamPage>) => {
      await waitFor(() => Object.entries(wanted).every(([key, value]) => viewer.pages.at(-1)?.[key as keyof RemoteStreamPage] === value), 10_000);
      return viewer.pages.at(-1)!;
    };
    // Nobody holds the page yet: it has the browser window's size.
    let page = await shown({ width: window[0], height: window[1], sizing: 'free' });
    expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'viewport', width: 700, height: 500, fit: false as unknown as true } }))).toThrow('fit must be true');
    await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'viewport', width: 700, height: 500, fit: true } });
    page = await shown({ width: 700, height: 500, sizing: 'fit' });
    expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([700, 500]);
    // The agent pins the very size the viewer fitted: the viewer is told, though nothing moved.
    await agent.call('browser.command', { threadId, tabId, action: { kind: 'resize', width: 700, height: 500 } });
    page = await shown({ width: 700, height: 500, sizing: 'pinned' });
    // The agent's reset gives the page back to its viewers, at the size the viewer fitted it to, not the window's.
    await agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro' } });
    page = await shown({ width: 393, sizing: 'pinned' });
    // A view's own follow, sent before it heard that the agent chose that size, arrives late: it is dropped.
    await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'viewport', width: 640, height: 480, fit: true, follow: true } });
    expect((await evaluate('[innerWidth, innerHeight]', tabId) as number[])[0]).toBe(393);
    await agent.call('browser.command', { threadId, tabId, action: { kind: 'reset-viewport' } });
    page = await shown({ width: 700, height: 500, sizing: 'free' });
    // On a page nobody holds, it is followed, as a fit.
    expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'viewport', width: 640, height: 480, follow: true } }))).toThrow('with fit true');
    await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'viewport', width: 640, height: 480, fit: true, follow: true } });
    page = await shown({ width: 640, height: 480, sizing: 'fit' });
    // The agent picks a size while a view's follow is on its way: resizes take turns, and a follow whose
    // turn comes after the agent's leaves the page at the agent's size.
    const preset = agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro' } });
    await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'viewport', width: 640, height: 480, fit: true, follow: true } });
    await preset;
    expect((await evaluate('[innerWidth, innerHeight]', tabId) as number[])[0]).toBe(393);
    page = await shown({ width: 393, sizing: 'pinned' });
    // A size the viewer chose stays, the browser window's included.
    await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'viewport', width: 600, height: 400 } });
    page = await shown({ width: 600, height: 400, sizing: 'pinned' });
    await owner.call('browser.remoteInput', { threadId, frameId: page.id, input: { kind: 'reset-viewport' } });
    page = await shown({ width: window[0], height: window[1], sizing: 'pinned' });
    // A frame asked for, as a client from before the stream does, says it too.
    expect((await seen(owner, { threadId, tabId })).sizing).toBe('pinned');
    await agent.call('browser.command', { threadId, tabId, action: { kind: 'reset-viewport' } });
    await shown({ width: 640, height: 480, sizing: 'free' });
    expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([640, 480]);
  } finally { viewer.socket.close(); }
}, 120_000);

real('Forward with nothing ahead and an address that downloads leave a resting page where it was: its viewer is told the page again, and a tap on it lands', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  const tap = (page: RemoteStreamPage): RemoteBrowserInput => ({ kind: 'tap', x: 200 / page.width, y: 140 / page.height, width: page.width, height: page.height });
  // A tab the agent opens has a blank page behind it: nothing lies ahead of it, which is the same path as Back with nothing behind.
  const moves: RemoteBrowserInput[] = [{ kind: 'history', direction: 'forward' }, { kind: 'navigate', url: url('/download/tool.sh') }];
  for (const move of moves) {
    const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
    const answer = await owner.call('browser.remoteStream', { threadId, tabId });
    if (!('path' in answer)) throw new Error('a tab of the core\'s own Chromium is streamed');
    const viewer = watch(harness.url + answer.path);
    try {
      // The page draws nothing: once its first pictures are in, none comes unless the core sends a still.
      await waitFor(() => viewer.pictures.length > 0 && Date.now() - viewer.pictures.at(-1)!.at > 1000, 20_000);
      const before = viewer.pages.at(-1)!, told = viewer.pages.length;
      await owner.call('browser.remoteInput', { threadId, frameId: before.id, input: move });
      // The page stayed, yet what the viewer was shown is retired, as the view takes it (`RemoteBrowser.svelte`).
      expect(await evaluate('[location.href, document.title]', tabId)).toEqual([url(), 'Fixture']);
      expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: before.id, input: tap(before) }))).toThrow('refresh');
      // A still of it comes, after a page of its own.
      await waitFor(() => viewer.pages.length > told && viewer.pictures.at(-1)?.page === viewer.pages.at(-1), 10_000);
      const after = viewer.pages.at(-1)!;
      expect(after.id).not.toBe(before.id);
      expect(after).toMatchObject({ tabId, url: url(), title: 'Fixture', width: before.width, height: before.height });
      await owner.call('browser.remoteInput', { threadId, frameId: after.id, input: tap(after) });
      for (let i = 0; i < 100 && await evaluate('document.title', tabId) !== 'clicked'; i++) await Bun.sleep(50);
      expect(await evaluate('document.title', tabId)).toBe('clicked');
    } finally { viewer.socket.close(); }
  }
}, 120_000);

real('an active stream reconnects and a pending stream opens on the new profile', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await evaluate("document.title = 'Before switching'", tabId);
  const offer = async () => {
    const answer = await owner.call('browser.remoteStream', { threadId, tabId, maxWidth: 400 });
    if (!('path' in answer)) throw new Error('a tab of the core\'s own Chromium is streamed');
    return harness.url + answer.path;
  };
  const viewer = watch(await offer());
  try {
    await waitFor(() => viewer.pictures.length > 0, 20_000);
    expect(viewer.pages[0]).toMatchObject({ tabId, title: 'Before switching' });
    const pending = await offer();
    await owner.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'private' } });
    await waitFor(() => viewer.closed !== undefined, 10_000);
    expect(viewer.closed).toBe(BrowserStreamClose.Reconnect);
    const replacement = watch(pending);
    try {
      await waitFor(() => replacement.pictures.length > 0 || replacement.closed !== undefined, 20_000);
      expect(replacement.pictures[0]?.page).toMatchObject({ tabId, title: 'Fixture' });
    } finally { replacement.socket.close(); }
  } finally { viewer.socket.close(); }
}, 90_000);

real('a moving page comes at the pace of the acknowledgements, a viewer that holds one back is sent nothing more, and the stream ends with its connection', async () => {
  const { harness, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  const client = await harness.connect();
  await client.call('threads.subscribe', { threadId });
  const answer = await client.call('browser.remoteStream', { threadId, tabId, maxWidth: 800, quality: 60 });
  if (!('path' in answer)) throw new Error('a tab of the core\'s own Chromium is streamed');
  const viewer = watch(harness.url + answer.path);
  await waitFor(() => viewer.pictures.length > 3, 20_000);
  const from = viewer.pictures.length, started = Date.now();
  await Bun.sleep(2000);
  const rate = (viewer.pictures.length - from) / ((Date.now() - started) / 1000);
  // Each picture is acknowledged 100 ms after it came and Chromium keeps two unacknowledged: some twenty a second, never the screen's sixty.
  expect(rate).toBeLessThan(35);
  // A busy machine draws few of them: 3 a second on an Intel Mac. They keep coming all the same.
  await waitFor(() => viewer.pictures.length > from + 6, 20_000);
  // The still that opens the stream included, which the page shrinks itself.
  expect(Math.max(...viewer.pictures.map(one => size(one.jpeg).width))).toBe(800);

  // An unacknowledged picture holds the next ones back: nothing queues on a slow link.
  const held = watch(harness.url + ((await client.call('browser.remoteStream', { threadId, tabId, maxWidth: 800 })) as { path: string }).path, true);
  // The same client asked again: its first stream is replaced.
  await waitFor(() => viewer.closed !== undefined && held.pictures.length > 0, 20_000);
  expect(viewer.closed).toBe(1000);
  await Bun.sleep(1200);
  expect(held.pictures.length).toBeLessThanOrEqual(2);
  const before = held.pictures.length;
  held.release();
  await waitFor(() => held.pictures.length > before + 3, 10_000);

  // Leaving the conversation ends the stream; so does the connection going.
  await client.call('threads.unsubscribe', { threadId });
  await waitFor(() => held.closed !== undefined, 10_000);
  expect(held.closed).toBe(BrowserStreamClose.Refused);
  await client.call('threads.subscribe', { threadId });
  const last = watch(harness.url + ((await client.call('browser.remoteStream', { threadId, tabId })) as { path: string }).path);
  await waitFor(() => last.pictures.length > 0, 20_000);
  client.close();
  await waitFor(() => last.closed !== undefined, 10_000);

  // An archive may precede tab teardown: no more pictures go to that conversation.
  const archivedClient = await harness.connect(), active = harness.core.threads.require(threadId);
  try {
    await archivedClient.call('threads.subscribe', { threadId });
    const archived = watch(harness.url + ((await archivedClient.call('browser.remoteStream', { threadId, tabId, maxWidth: 800 })) as { path: string }).path);
    await waitFor(() => archived.pictures.length > 0, 20_000);
    // Keep the tab alive to exercise delivery while archive cleanup has not run.
    harness.core.journal.putThread({ ...active, archived: true });
    await waitFor(() => archived.closed !== undefined, 5000);
    expect(archived.closed).toBe(BrowserStreamClose.Refused);
  } finally { harness.core.journal.putThread(active); archivedClient.close(); }
}, 120_000);

real('a phone paired with another member of the group is pushed the frames through it', async () => {
  const { harness: b, agent, threadId } = browserFixture;
  const a = await startTestCore();
  try {
    await a.core.group.create('Home');
    const { invite } = await a.core.group.invite();
    await b.core.group.join(invite);
    const coreId = b.core.coordination.card().coreId, relay = groupRelayUrl(a.url, coreId);
    const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
    const phone = await connect(a.url, '', { grant: a.core.sessions.grant().grant, client: { name: 'pwa', version: '1' } });
    const { ticket } = await phone.call('group.ticket', { coreId });
    const onB = await connect(relay, '', { ticket, relay: phone.session!.token, client: { name: 'pwa', version: '1' } });
    try {
      // A paired device watches the conversation it is subscribed to, as it asks for its frames.
      await onB.call('threads.subscribe', { threadId });
      const answer = await onB.call('browser.remoteStream', { threadId, tabId, maxWidth: 800 });
      if (!('path' in answer)) throw new Error('a tab of the core\'s own Chromium is streamed');
      // The path sits under the address the phone reaches that machine at: the relay's route.
      const viewer = watch(relay + answer.path);
      await waitFor(() => viewer.pictures.length > 5, 30_000);
      expect(viewer.pages[0]).toMatchObject({ tabId, title: 'Moving' });
      expect(size(viewer.pictures.at(-1)!.jpeg).width).toBe(800);
      expect(a.core.relays.size).toBe(2);
      // Nothing but a ticket the other machine gave opens a stream through the relay.
      const unknown = watch(`${relay}/browser-stream/${'a'.repeat(32)}`);
      await waitFor(() => unknown.closed !== undefined, 10_000);
      expect(unknown.pictures).toHaveLength(0);
      // The tab closes on b: the phone hears why through a.
      await agent.call('browser.command', { threadId, tabId, action: { kind: 'close' } });
      await waitFor(() => viewer.closed !== undefined, 10_000);
      expect(viewer.closed).toBe(BrowserStreamClose.TabGone);
      await waitFor(() => a.core.relays.size === 1, 10_000);
    } finally { onB.close(); phone.close(); }
  } finally {
    await Promise.all([a.core.group.close(), b.core.group.close()]);
    await a.stop();
  }
}, 120_000);
