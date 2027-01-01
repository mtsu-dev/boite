import { expect } from 'bun:test';
import { createBrowserFixture } from './browser/fixture.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real, url } = browserFixture;

real('a recording keeps every picture of a page that draws slower than the take', async () => {
  const { agent, threadId } = browserFixture;
  // Skipping every second picture leaves half of them, plus the one that opens the take: 5.2 a second of 10, 1.6 of 2.5.
  // An encoder that falls behind drops pictures by design, down to 1.9 a second of 10 on a loaded Intel macOS runner,
  // where a page at 10 would measure the runner. Of 2.5 that runner kept 1.98 at worst, so macOS sees that skip too.
  const { hz, least } = process.platform === 'darwin' ? { hz: 2.5, least: 1.8 } : { hz: 10, least: 6 };
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url(`/ticking?hz=${hz}`) } });
  // That runner can be busier still, at 0.97 of 2.5 (2026-12-27). A core that skips reaches `least` in no take, so one is enough.
  let best = 0;
  for (let take = 0; take < 4 && best <= least; take++) {
    await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
    await Bun.sleep(5000);
    const { recording, tabId } = await agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } });
    best = Math.max(best, (recording!.frames ?? 0) / (recording!.durationMs / 1000));
    await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-discard', recordingId: recording!.id } });
  }
  expect(best).toBeGreaterThan(least);
}, 150_000);

real('a take stopped as soon as it starts still holds a video', async () => {
  const { agent, threadId } = browserFixture;
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
  const { recording, tabId } = await agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } });
  expect(recording).toMatchObject({ mime: 'video/mp4', reason: 'stopped' });
  const { value } = await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-read', recordingId: recording!.id, offset: 0, maxBytes: 1024 } });
  expect(Buffer.from((value as { base64: string }).base64, 'base64').subarray(4, 8).toString()).toBe('ftyp');
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-discard', recordingId: recording!.id } });
}, 60_000);

real('a recording is an MP4 made in the browser itself, and one left running when the turn ends is thrown away', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  const beforeStart = Date.now();
  await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
  const afterStart = Date.now();
  expect(await thrown(agent.call('browser.command', { threadId, action: { kind: 'recording-start' } }))).toThrow('already running');
  // A slow encoder drops frames by design: 20 to 30 a second on an idle machine, 2 on a loaded Intel macOS runner.
  // The take lasts 4 s, then until it has drawn more than 10; a take that draws nothing still fails at the deadline.
  await Bun.sleep(4000);
  let drawn = await harness.core.browser.recordedFrames(tabId!);
  for (const deadline = Date.now() + 60_000; drawn <= 10 && Date.now() < deadline; drawn = await harness.core.browser.recordedFrames(tabId!)) await Bun.sleep(250);
  const beforeStop = Date.now();
  const { recording } = await agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } });
  const afterStop = Date.now();
  expect(recording).toMatchObject({ mime: 'video/mp4', codec: 'h264', reason: 'stopped', frameRate: 30 });
  expect(recording!.bytes).toBeGreaterThan(1000);
  expect(recording!.frames).toBeGreaterThanOrEqual(drawn);
  expect(recording!.frames).toBeGreaterThan(10);
  // The take lasted from its start to its stop, as the calls around them saw it.
  expect(recording!.durationMs).toBeGreaterThanOrEqual(beforeStop - afterStart);
  expect(recording!.durationMs).toBeLessThanOrEqual(afterStop - beforeStart);
  const chunk = (await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-read', recordingId: recording!.id, offset: 0, maxBytes: 1024 } })).value as { base64: string; nextOffset: number; done: boolean };
  expect(Buffer.from(chunk.base64, 'base64').subarray(4, 8).toString()).toBe('ftyp');
  expect(chunk).toMatchObject({ nextOffset: 1024, done: false });
  await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-discard', recordingId: recording!.id } });
  await agent.call('browser.command', { threadId, action: { kind: 'recording-start' } });
  const finished = owner.next('turn.finished', row => row.threadId === threadId, 10_000);
  await owner.call('turns.start', { threadId, prompt: 'hello' });
  await finished; await Bun.sleep(300);
  expect(await thrown(agent.call('browser.command', { threadId, action: { kind: 'recording-stop' } }))).toThrow('discarded');
}, 150_000);
