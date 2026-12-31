import { expect, test } from 'bun:test';
import { MAX_HEIGHT, screencastSurface, type StreamCdp } from '../src/browser/frames.ts';
import {
  motionScale, PushStream, SCREENCAST_ACK_PACE_MS, SCREENCAST_DRIVEN_MS, SCREENCAST_DRIVEN_PACE_MS, SCREENCAST_MOTION_MIN_WIDTH, SCREENCAST_SETTLE_MS, StreamWire, VIEWER_OUTPUT_LIMIT, type Picture,
} from '../src/browser/push-stream.ts';
import { RemoteDrive } from '../src/browser/remote-drive.ts';
import { jpegSize } from '../src/browser/shrink.ts';
import { thrown } from './settle.ts';

const JPEG = Buffer.from('picture').toString('base64');

/** A DevTools connection that records what it is sent and lets the test play Chromium's screencast. */
function fakeCdp() {
  const sent: { method: string; params: Record<string, unknown>; at: number }[] = [];
  const listeners = new Set<(params: Record<string, unknown>, sessionId: string | undefined) => void>();
  let frames = 0;
  const cdp: StreamCdp = {
    send: async <T>(method: string, params: Record<string, unknown> = {}) => {
      sent.push({ method, params, at: Date.now() });
      if (method === 'Target.attachToTarget') return { sessionId: 'viewer' } as T;
      if (method === 'Page.captureScreenshot') return { data: Buffer.from('still').toString('base64') } as T;
      return {} as T;
    },
    on: (_method, listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  return {
    cdp, sent,
    /** Chromium draws a picture, of `params.data` on the surface `params.metadata` announces when given. */
    draw(params: Record<string, unknown> = {}) { const sessionId = ++frames; for (const listener of listeners) listener({ data: JPEG, ...params, sessionId }, 'viewer'); return sessionId; },
    of: (method: string) => sent.filter(one => one.method === method),
    get listening() { return listeners.size; },
  };
}

const text = (picture: Picture) => Buffer.from(picture.jpeg).toString();
const settle = () => Bun.sleep(5);

test.each(['still', 'frame', 'unavailable'])('a stream that misses its first capture recovers or asks to reconnect (%s)', async outcome => {
  const chromium = fakeCdp(), taken: Picture[] = [];
  let captures = 0;
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 400, quality: 70 }, async run => {
    if (++captures === 1) {
      if (outcome === 'frame') chromium.draw();
      throw new Error('Unable to capture screenshot');
    }
    if (outcome === 'unavailable') throw new Error('No surface');
    return run();
  });
  stream.attach(picture => taken.push(picture));
  try {
    if (outcome === 'unavailable') expect(await thrown(stream.start())).toThrow('first picture');
    else {
      await stream.start();
      expect(taken.map(text)).toEqual([outcome === 'frame' ? 'picture' : 'still']);
    }
    expect(captures).toBe(outcome === 'frame' ? 1 : 2);
  } finally { stream.close(); }
});

test('a stream opens with a still, hands on each picture and acknowledges it no sooner than the pace after it came', async () => {
  const chromium = fakeCdp(), taken: Picture[] = [];
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 1280, quality: 70 }, run => run());
  stream.attach(picture => taken.push(picture));
  await stream.start();
  // A page at rest draws nothing for a new screencast: the viewer is shown a still at once.
  expect(chromium.of('Page.startScreencast').map(one => one.params)).toEqual([{ format: 'jpeg', quality: 70, maxWidth: 1280, maxHeight: 4320 }]);
  expect(taken.map(text)).toEqual(['still']);
  const drawnAt = Date.now(), id = chromium.draw();
  expect(taken.map(text)).toEqual(['still', 'picture']);
  // Not acknowledged until the viewer has it.
  await Bun.sleep(SCREENCAST_ACK_PACE_MS + 30);
  expect(chromium.of('Page.screencastFrameAck')).toHaveLength(0);
  taken[1]!.ack(); taken[1]!.ack();
  await settle();
  expect(chromium.of('Page.screencastFrameAck').map(one => one.params)).toEqual([{ sessionId: id }]);
  // Acknowledged at once by the viewer, held back for Chromium.
  const nextAt = Date.now(), next = chromium.draw();
  taken[2]!.ack();
  await settle();
  expect(chromium.of('Page.screencastFrameAck')).toHaveLength(1);
  await Bun.sleep(SCREENCAST_ACK_PACE_MS);
  const acks = chromium.of('Page.screencastFrameAck');
  expect(acks.map(one => one.params)).toEqual([{ sessionId: id }, { sessionId: next }]);
  expect(acks[1]!.at - nextAt).toBeGreaterThanOrEqual(SCREENCAST_ACK_PACE_MS - 2);
  expect(drawnAt).toBeLessThanOrEqual(nextAt);
  stream.close();
  await settle();
  expect(chromium.listening).toBe(0);
  expect(chromium.of('Target.detachFromTarget').map(one => one.params)).toEqual([{ sessionId: 'viewer' }]);
  chromium.draw();
  expect(taken).toHaveLength(3);
});

test('wide pictures come at half size and lighter while the viewer scrolls, and a full still follows once the page rests', async () => {
  const chromium = fakeCdp(), taken: Picture[] = [];
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 2000, quality: 70 }, run => run());
  stream.attach(picture => { taken.push(picture); picture.ack(); });
  await stream.start();
  // A burst nobody scrolled for (an animation) stays whole.
  for (let i = 0; i < 5; i++) { chromium.draw(); await Bun.sleep(20); }
  await settle();
  expect(chromium.of('Page.startScreencast')).toHaveLength(1);
  await Bun.sleep(SCREENCAST_SETTLE_MS + 150);
  const before = taken.length;
  stream.scrolledAt = Date.now();
  // Deliver one burst in the same tick. A sleeping test can miss the whole motion window.
  for (let i = 0; i < 5; i++) chromium.draw();
  expect(taken.length).toBe(before + 5);
  // Nothing more is drawn: the screencast goes back to full size and the page is shown whole.
  await Bun.sleep(SCREENCAST_SETTLE_MS + 80);
  const full = { format: 'jpeg', quality: 70, maxWidth: 2000, maxHeight: 4320 };
  expect(chromium.of('Page.startScreencast').map(one => one.params)).toEqual([
    full, { format: 'jpeg', quality: 50, maxWidth: 1000, maxHeight: 2160 }, full,
  ]);
  expect(text(taken.at(-1)!)).toBe('still');
  expect(chromium.of('Page.captureScreenshot').at(-1)!.params).toEqual({ format: 'jpeg', quality: 70 });
  // Another width asked by the viewer restarts the screencast at it.
  stream.resize(640);
  await settle();
  expect(chromium.of('Page.startScreencast').at(-1)!.params).toMatchObject({ maxWidth: 640 });
  stream.close();
});

test('a picture smaller than the page asked for is refused, unless the page scrolls or the viewer just grew', async () => {
  const chromium = fakeCdp(), taken: Picture[] = [];
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 1920, quality: 70 }, run => run());
  stream.attach(picture => { taken.push(picture); picture.ack(); });
  const draw = (width: number, height: number, deviceWidth: number, deviceHeight: number) => {
    const jpeg = Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, height >> 8, height & 255, width >> 8, width & 255, 3, 0]);
    chromium.draw({ data: jpeg.toString('base64'), metadata: { deviceWidth, deviceHeight } });
    return taken.at(-1)!.surface!.width === deviceWidth;
  };
  try {
    await stream.start();
    expect(draw(1920, 1080, 1920, 1080)).toBe(true);
    expect(draw(300, 169, 1920, 1080)).toBe(false);
    // A tall page in motion is as high as its pictures may be then.
    expect(draw(897, 2160, 1080, 2600)).toBe(true);
    // Not much smaller: shown, and a page at rest is shown whole after it.
    await Bun.sleep(SCREENCAST_SETTLE_MS + 400);
    const stills = chromium.of('Page.captureScreenshot').length;
    expect(draw(1268, 713, 1920, 1080)).toBe(true);
    await until(() => chromium.of('Page.captureScreenshot').length === stills + 1);
    // A whole one follows at once: the only still is that of two pictures in a row.
    draw(1141, 642, 1920, 1080);
    draw(1920, 1080, 1920, 1080);
    await until(() => chromium.of('Page.captureScreenshot').length === stills + 2);
    await Bun.sleep(300);
    expect(chromium.of('Page.captureScreenshot')).toHaveLength(stills + 2);
    // A viewer made narrower while it scrolls is still sent the pictures of a movement.
    stream.scrolledAt = Date.now();
    for (let i = 0; i < 5; i++) draw(960, 540, 1920, 1080);
    stream.resize(1100);
    await settle();
    expect(chromium.of('Page.startScreencast').at(-1)!.params).toMatchObject({ maxWidth: 960 });
    // Chromium rounds the height of a wide page, then its width to it.
    stream.resize(950);
    expect(draw(947, 148, 1920, 300)).toBe(true);
    stream.resize(600);
    expect(draw(600, 338, 1920, 1080)).toBe(true);
    // One was on its way when the viewer grew; none is once a picture has the new width.
    stream.resize(900);
    expect(draw(600, 337, 1920, 1080)).toBe(true);
    expect(draw(900, 506, 1920, 1080)).toBe(true);
    expect(draw(600, 338, 1920, 1080)).toBe(false);
  } finally { stream.close(); }
});

test('a still has the width that is asked for: a smaller picture is refused after it, and no other still follows', async () => {
  const chromium = fakeCdp(), taken: Picture[] = [];
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 600, quality: 70 }, run => run());
  stream.attach(picture => { taken.push(picture); picture.ack(); });
  const draw = (width: number, height: number) => {
    const jpeg = Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, height >> 8, height & 255, width >> 8, width & 255, 3, 0]);
    chromium.draw({ data: jpeg.toString('base64'), metadata: { deviceWidth: 1920, deviceHeight: 1080 } });
    return taken.at(-1)!.surface!.width === 1920;
  };
  try {
    await stream.start();
    stream.resize(900);
    await Bun.sleep(150);
    // On its way when the viewer grew: shown, and drawn again unless something else does it first.
    expect(draw(600, 338)).toBe(true);
    await until(() => chromium.of('Page.captureScreenshot').length === 2);
    await settle();
    expect(draw(600, 337)).toBe(false);
    await Bun.sleep(400);
    expect(chromium.of('Page.captureScreenshot')).toHaveLength(2);
  } finally { stream.close(); }
});

test('a whole picture has twice the pixels of the page where a card draws it', () => {
  const at = (width: number, height: number, scale: number) => screencastSurface(
    { metadata: { deviceWidth: 780, deviceHeight: 1200 } },
    Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, height >> 8, height & 255, width >> 8, width & 255, 3, 0]), 1560, MAX_HEIGHT, scale)!.width;
  expect(at(1560, 2400, 2)).toBe(780);
  expect(at(927, 1426, 2)).toBe(927);
  expect(at(927, 1426, 1)).toBe(780);
});

test('a page shown no wider than a panel scrolls in whole pictures', async () => {
  expect(motionScale(SCREENCAST_MOTION_MIN_WIDTH)).toBe(1);
  expect(motionScale(SCREENCAST_MOTION_MIN_WIDTH * 1.5)).toBeCloseTo(2 / 3);
  expect(motionScale(3840)).toBe(0.5);
  const chromium = fakeCdp(), taken: Picture[] = [];
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: SCREENCAST_MOTION_MIN_WIDTH, quality: 70 }, run => run());
  stream.attach(picture => { taken.push(picture); picture.ack(); });
  await stream.start();
  stream.scrolledAt = Date.now();
  for (let i = 0; i < 5; i++) { chromium.draw(); await Bun.sleep(20); }
  await Bun.sleep(SCREENCAST_SETTLE_MS + 80);
  expect(chromium.of('Page.startScreencast').map(one => one.params)).toEqual([{ format: 'jpeg', quality: 70, maxWidth: SCREENCAST_MOTION_MIN_WIDTH, maxHeight: 4320 }]);
  expect(taken.slice(0, 6).map(text)).toEqual(['still', 'picture', 'picture', 'picture', 'picture', 'picture']);
  stream.close();
});

test('two viewers of one tab take a still each once a burst ends, then none for each other while the page rests', async () => {
  // Chromium draws the page again on every screencast of the tab for a still any viewer takes, a few
  // milliseconds after it is asked; the tab takes its stills one at a time.
  const sessions: string[] = [], listeners = new Set<(params: Record<string, unknown>, sessionId: string | undefined) => void>();
  let shown = 'page', frames = 0, stills = 0, lock: Promise<unknown> = Promise.resolve();
  const drawn = () => {
    for (const session of sessions) { const sessionId = ++frames; for (const listener of listeners) listener({ data: Buffer.from(shown).toString('base64'), sessionId }, session); }
  };
  const cdp: StreamCdp = {
    send: async <T>(method: string) => {
      if (method === 'Target.attachToTarget') { sessions.push(`viewer-${sessions.length}`); return { sessionId: sessions.at(-1) } as T; }
      if (method === 'Page.captureScreenshot') { stills++; setTimeout(drawn, 5); await Bun.sleep(25); return { data: Buffer.from('still').toString('base64') } as T; }
      return {} as T;
    },
    on: (_method, listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  const oneAtATime = <T>(run: () => Promise<T>): Promise<T> => { const next = lock.then(run); lock = next.catch(() => {}); return next; };
  const streams = [0, 1].map(() => new PushStream(cdp, 'target', { maxWidth: 1280, quality: 70 }, oneAtATime));
  const taken: string[][] = [[], []];
  streams.forEach((stream, i) => stream.attach(picture => { taken[i]!.push(text(picture)); picture.ack(); }));
  for (const stream of streams) await stream.start();
  await Bun.sleep(SCREENCAST_SETTLE_MS + SCREENCAST_ACK_PACE_MS + 100);
  // The page changes faster than Chromium is let go: either viewer may have missed its last picture.
  stills = 0;
  const before = taken.map(pictures => pictures.length);
  for (const page of ['b', 'c', 'd']) { shown = page; drawn(); await Bun.sleep(20); }
  await Bun.sleep(1500);
  expect(stills).toBe(2);
  taken.forEach((pictures, i) => expect(pictures.slice(before[i]).filter(picture => picture === 'still')).toEqual(['still']));
  for (const stream of streams) stream.close();
});

test('a still wider than the viewer shows is shrunk by the page, and goes as taken when the page cannot', async () => {
  // A JPEG's first bytes: start of image, then a frame of 1300 by 2400.
  const wide = Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x05, 0x14, 0x09, 0x60, 0x03, 0x01, 0x22, 0x00]);
  expect(jpegSize(wide)).toEqual({ width: 2400, height: 1300 });
  expect(jpegSize(Buffer.from('still'))).toBeNull();
  const chromium = fakeCdp(), taken: Picture[] = [];
  let page: 'shrinks' | 'throws' = 'shrinks';
  const send = chromium.cdp.send;
  chromium.cdp.send = (async (method: string, params: Record<string, unknown> = {}, sessionId?: string) => {
    const answer = await send(method, params, sessionId);
    if (method === 'Page.captureScreenshot') return { data: wide.toString('base64') };
    if (method === 'Page.getFrameTree') return { frameTree: { frame: { id: 'main' } } };
    if (method === 'Page.createIsolatedWorld') return { executionContextId: 7 };
    if (method === 'Runtime.callFunctionOn') return page === 'shrinks' ? { result: { value: Buffer.from('shrunk').toString('base64') } } : { exceptionDetails: {} };
    return answer;
  }) as StreamCdp['send'];
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 1000, quality: 70 }, run => run());
  stream.attach(picture => taken.push(picture));
  await stream.start();
  expect(taken.map(text)).toEqual(['shrunk']);
  expect(chromium.of('Runtime.callFunctionOn').at(-1)!.params).toMatchObject({
    executionContextId: 7, arguments: [{ value: wide.toString('base64') }, { value: 1000 }, { value: 70 }],
  });
  // A viewer as wide as the picture is sent it as it was taken, without a trip through the page.
  stream.resize(2400);
  await stream.still();
  expect(Buffer.from(taken.at(-1)!.jpeg).equals(wide)).toBe(true);
  expect(chromium.of('Runtime.callFunctionOn')).toHaveLength(1);
  stream.resize(1000);
  page = 'throws';
  await stream.still();
  expect(Buffer.from(taken.at(-1)!.jpeg).equals(wide)).toBe(true);
  expect(chromium.of('Runtime.callFunctionOn')).toHaveLength(2);
  stream.close();
});

test('pictures wait for a viewer up to the limit; one past it is dropped and acknowledged', async () => {
  const chromium = fakeCdp();
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 1280, quality: 70 }, run => run());
  await stream.start();
  // The clock's millisecond turns while the last picture is handled: its acknowledgement still follows the one before it.
  const clock = Date.now, at = clock();
  let reads = 0;
  try {
    Date.now = () => at;
    for (let i = 0; i < VIEWER_OUTPUT_LIMIT; i++) chromium.draw();
    Date.now = () => (reads++ === 0 ? at : at + 1);
    chromium.draw();
  } finally {
    Date.now = clock;
  }
  await Bun.sleep(SCREENCAST_ACK_PACE_MS + 30);
  // The still took one place, so two pictures found the queue full; their timers may fire in either order.
  const acknowledged = chromium.of('Page.screencastFrameAck').map(one => one.params);
  expect(acknowledged.sort((a, b) => Number(a.sessionId) - Number(b.sessionId))).toEqual([{ sessionId: VIEWER_OUTPUT_LIMIT }, { sessionId: VIEWER_OUTPUT_LIMIT + 1 }]);
  const taken: Picture[] = [];
  stream.attach(picture => taken.push(picture));
  expect(taken).toHaveLength(VIEWER_OUTPUT_LIMIT);
  stream.close();
});

test('a viewer\'s input lets Chromium go at once, and pictures come at the driven pace until it stops driving', async () => {
  const chromium = fakeCdp(), taken: Picture[] = [];
  const stream = new PushStream(chromium.cdp, 'target', { maxWidth: 1280, quality: 70 }, run => run());
  stream.attach(picture => { taken.push(picture); picture.ack(); });
  await stream.start();
  // An animation: two pictures Chromium waits on, held for the slow pace.
  const first = chromium.draw(), second = chromium.draw();
  await settle();
  expect(chromium.of('Page.screencastFrameAck')).toHaveLength(0);
  // The viewer taps: both go now, so the picture showing the tap is drawn next.
  stream.drove();
  expect(chromium.of('Page.screencastFrameAck').map(one => one.params)).toEqual([{ sessionId: first }, { sessionId: second }]);
  const drivenAt = Date.now(), driven = chromium.draw();
  await Bun.sleep(SCREENCAST_DRIVEN_PACE_MS + 15);
  const acks = chromium.of('Page.screencastFrameAck');
  expect(acks.at(-1)!.params).toEqual({ sessionId: driven });
  expect(acks.at(-1)!.at - drivenAt).toBeGreaterThanOrEqual(SCREENCAST_DRIVEN_PACE_MS - 2);
  expect(acks.at(-1)!.at - drivenAt).toBeLessThan(SCREENCAST_ACK_PACE_MS);
  // Once the viewer stopped, the page is only watched: the slow pace again.
  await Bun.sleep(SCREENCAST_DRIVEN_MS);
  const watchedAt = Date.now(), watched = chromium.draw();
  await Bun.sleep(SCREENCAST_DRIVEN_PACE_MS + 15);
  expect(chromium.of('Page.screencastFrameAck').at(-1)!.params).toEqual({ sessionId: driven });
  await Bun.sleep(SCREENCAST_ACK_PACE_MS - SCREENCAST_DRIVEN_PACE_MS);
  expect(chromium.of('Page.screencastFrameAck').at(-1)!.params).toEqual({ sessionId: watched });
  expect(chromium.of('Page.screencastFrameAck').at(-1)!.at - watchedAt).toBeGreaterThanOrEqual(SCREENCAST_ACK_PACE_MS - 2);
  stream.close();
});

test('one picture is on the wire at a time and only the newest waits behind it', () => {
  const written: string[] = [], acked: string[] = [];
  const wire = new StreamWire(picture => written.push(text(picture)));
  const picture = (name: string): Picture => ({ jpeg: Buffer.from(name), ack: () => acked.push(name) });
  wire.offer(picture('a')); wire.offer(picture('b')); wire.offer(picture('c')); wire.offer(picture('d'));
  expect(written).toEqual(['a']);
  // Never sent, yet Chromium is released for them.
  expect(acked).toEqual(['b', 'c']);
  wire.acked();
  expect(written).toEqual(['a', 'd']);
  expect(acked).toEqual(['b', 'c', 'a']);
  wire.offer(picture('e'));
  wire.close();
  expect(acked).toEqual(['b', 'c', 'a', 'd', 'e']);
  expect(written).toEqual(['a', 'd']);
});

test.each([
  ['the renderer died with its screencast', 'restart'],
  ['the page changed and its screencast was started again', 'stale'],
] as const)('a viewer that holds a frame is not told the page is unchanged by a screencast that drew nothing yet: %s', async (_when, change) => {
  const chromium = fakeCdp();
  const tab = { id: 'tab', targetId: 'target', threadId: 'thread', url: 'http://page/', engine: { cdp: chromium.cdp, hosted: false }, viewport: null, sizing: 'free', frame: null, sleep: {} };
  const drive = new RemoteDrive({
    require: () => ({ archived: false }), tabOf: () => tab, use: (_tab: unknown, run: () => unknown) => run(),
    evaluate: async () => ({ width: 800, height: 600, title: 'Page', href: tab.url, origin: 1, dpr: 1 }),
  } as unknown as ConstructorParameters<typeof RemoteDrive>[0]);
  const connection = { id: 'viewer', subscriptions: new Set(['thread']) } as unknown as Parameters<RemoteDrive['remoteFrame']>[1];
  const starts = () => chromium.of('Page.startScreencast').length;
  /** Asks for a frame, and lets Chromium draw at the start of a screencast it answers. */
  const pull = async (answered: number, after?: string) => {
    let done = false;
    const answer = drive.remoteFrame({ threadId: 'thread', tabId: 'tab', ...(after === undefined ? {} : { after }) }, connection).finally(() => { done = true; });
    while (starts() < answered && !done) await settle();
    chromium.draw();
    return answer;
  };
  const first = await pull(1);
  // Chromium sends nothing for the next screencast, until it is started once more.
  drive[change](tab as unknown as Parameters<RemoteDrive['restart']>[0]);
  await Bun.sleep(130);
  try {
    const next = await pull(3, first.id);
    expect(next).not.toHaveProperty('unchanged');
    expect(next).toMatchObject({ base64: JPEG, width: 800 });
    expect(next.id).not.toBe(first.id);
  } finally { drive.dropTab('tab'); }
}, 20_000);

/** A page fitted to 984 by 1458, whose pictures Chromium announces on that surface whatever their own size. */
function fittedPage() {
  const chromium = fakeCdp(), sized: unknown[] = [], viewport = { width: 984, height: 1458 };
  const tab = {
    id: 'tab', targetId: 'target', threadId: 'thread', url: 'http://page/', engine: { cdp: chromium.cdp, hosted: false }, viewport, sizing: 'fit', frame: null, sleep: {},
    page: { send: async (_method: string, params: unknown) => { sized.push(params); } },
  };
  const drive = new RemoteDrive({
    require: () => ({ archived: false }), tabOf: () => tab, use: (_tab: unknown, run: () => unknown) => run(), screen: (_tab: unknown, run: () => unknown) => run(),
    evaluate: async () => ({ ...viewport, title: 'Page', href: tab.url, origin: 1, dpr: 1 }),
  } as unknown as ConstructorParameters<typeof RemoteDrive>[0]);
  const connection = { id: 'viewer', subscriptions: new Set(['thread']) } as unknown as Parameters<RemoteDrive['remoteStream']>[1];
  const draw = (width: number, height: number) => chromium.draw({
    data: Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, height >> 8, height & 255, width >> 8, width & 255, 3, 0]).toString('base64'),
    metadata: { deviceWidth: viewport.width, deviceHeight: viewport.height },
  });
  return { chromium, drive, connection, viewport, sized, draw };
}

const until = async (done: () => boolean) => { for (const end = Date.now() + 3000; !done() && Date.now() < end;) await settle(); };

test('a pulled frame waits past the pictures of another shape than the surface Chromium announces', async () => {
  const { chromium, drive, connection, viewport, sized, draw } = fittedPage();
  let answered = false;
  const answer = drive.remoteFrame({ threadId: 'thread', tabId: 'tab', maxWidth: 492 }, connection).finally(() => { answered = true; });
  try {
    await until(() => chromium.of('Page.startScreencast').length === 1);
    // The browser window's 1280 by 713, once before the page gets its size back and once after.
    draw(492, 274);
    await until(() => sized.length === 1);
    await Bun.sleep(20);
    draw(492, 274);
    // The page shrunk into that window, in its own shape.
    draw(185, 274);
    await Bun.sleep(20);
    expect(answered).toBe(false);
    draw(492, 729);
    const frame = await answer;
    if (!('base64' in frame)) throw new Error('expected a frame');
    expect(jpegSize(Buffer.from(frame.base64, 'base64'))).toEqual({ width: 492, height: 729 });
    expect(sized).toEqual([expect.objectContaining(viewport)]);
  } finally { drive.dropTab('tab'); }
});

test.each([['of another shape', 492], ['much smaller', 185]])('a picture %s than the surface Chromium announces is not shown: the page is sized again and a still follows', async (_kind, width) => {
  const { drive, connection, viewport, sized, draw } = fittedPage(), shown: string[] = [];
  const answer = drive.remoteStream({ threadId: 'thread', tabId: 'tab', maxWidth: 492 }, connection);
  if (!('path' in answer)) throw new Error('expected a stream');
  const socket = drive.openStream(answer.path.split('/').at(-1)!, {
    text() {}, buffered: () => 0, close() {}, drop() {},
    binary(bytes) { const size = jpegSize(bytes); shown.push(size ? `${size.width}x${size.height}` : Buffer.from(bytes).toString()); queueMicrotask(() => socket?.message('{"type":"ack"}')); },
  });
  try {
    await until(() => shown.length === 1);
    draw(492, 729);
    await until(() => shown.length === 2);
    expect(shown).toEqual(['still', '492x729']);
    // Past the still that settles a burst: the one that comes now is the repair's.
    await Bun.sleep(SCREENCAST_SETTLE_MS + 50);
    draw(width, 274);
    await until(() => shown.length === 3);
    expect(shown).toEqual(['still', '492x729', 'still']);
    expect(sized).toEqual([expect.objectContaining(viewport)]);
  } finally { socket?.closed(); }
});
