import { afterEach, expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
import { mergeWorkingChildren, workingChildren, type ThreadId, type ThreadSummary } from '@boite/contracts';
import {
  androidScreenLock, chatCovers, conversationWorks, coverOnFullscreen, openConversationWorks, KEEP_SCREEN_ON_STORAGE_KEY, KeepScreenOn, readKeepScreenOn, webScreenLock, type ScreenLock, type ScreenLoss
} from './keep-screen-on.svelte';

afterEach(() => localStorage.clear());

/** A lock that answers each request by hand: `grant` or `refuse` the oldest one waiting. */
function manualLock() {
  const waiting: { resolve: (release: () => void) => void; reject: (error: unknown) => void; lost: (why: ScreenLoss) => void }[] = [];
  const calls = { acquired: 0, released: 0, lost: [] as ((why: ScreenLoss) => void)[] };
  const lock: ScreenLock = {
    acquire: (lost) => new Promise((resolve, reject) => { waiting.push({ resolve, reject, lost }); })
  };
  return {
    lock, calls,
    pending: () => waiting.length,
    /** The device lets the oldest waiting request go before its grant is heard. */
    letGoBeforeGrant: () => waiting[0]!.lost('hidden'),
    async grant() {
      const next = waiting.shift()!;
      calls.acquired++;
      calls.lost.push(next.lost);
      next.resolve(() => { calls.released++; });
      await Promise.resolve(); await Promise.resolve();
    },
    async refuse(name = 'NotAllowedError') {
      waiting.shift()!.reject(new DOMException('Battery saver is on', name));
      await Promise.resolve(); await Promise.resolve();
    }
  };
}

test('the setting is off on a fresh device and the choice is kept on it', () => {
  expect(readKeepScreenOn()).toBe(false);
  const keep = new KeepScreenOn(manualLock().lock);
  expect(keep.enabled).toBe(false);
  keep.set(true);
  expect(localStorage.getItem(KEEP_SCREEN_ON_STORAGE_KEY)).toBe('on');
  expect(readKeepScreenOn()).toBe(true);
  keep.set(false);
  expect(localStorage.getItem(KEEP_SCREEN_ON_STORAGE_KEY)).toBeNull();
});

test('off, work holds nothing; on, one hold lasts the whole work and is given back when it ends', async () => {
  const device = manualLock();
  const keep = new KeepScreenOn(device.lock);
  keep.want(true);
  expect(device.pending()).toBe(0);
  keep.set(true);
  expect(device.pending()).toBe(1);
  await device.grant();
  expect(keep.state).toBe('held');
  // Status events come in bursts: the same answer asks nothing more.
  for (let i = 0; i < 20; i++) keep.want(true);
  expect(device.pending()).toBe(0);
  keep.want(false);
  expect(device.calls.released).toBe(1);
  expect(keep.state).toBe('off');
  // The setting turned off mid-work lets go at once too.
  keep.want(true);
  await device.grant();
  keep.set(false);
  expect(device.calls.released).toBe(2);
});

test('a refusal (battery saver) is shown, is not retried in a loop, and the next start of work asks again', async () => {
  const device = manualLock();
  const keep = new KeepScreenOn(device.lock, true);
  keep.want(true);
  await device.refuse();
  expect(keep.state).toBe('refused');
  // Still working, still visible: nothing asks again.
  for (let i = 0; i < 20; i++) keep.want(true);
  expect(device.pending()).toBe(0);
  // Work ends: the refusal stays readable in Settings.
  keep.want(false);
  expect(keep.state).toBe('refused');
  // The next work, or the app back in front, asks once more; a grant clears the refusal.
  keep.want(true);
  expect(device.pending()).toBe(1);
  await device.grant();
  expect(keep.state).toBe('held');
});

test('a refusal of a request made before the app hid does not block the hold asked on its return', async () => {
  const device = manualLock();
  const keep = new KeepScreenOn(device.lock, true);
  keep.want(true);
  // Hidden, then back in front, before the device answered the first request.
  keep.want(false);
  keep.want(true);
  await device.refuse();
  expect(keep.state).not.toBe('refused');
  expect(device.pending()).toBe(1);
  await device.grant();
  expect(keep.state).toBe('held');
  // A grant to the request made before the app hid is given back and asked anew: its lock goes with the hidden page.
  keep.want(false);
  expect(device.calls.released).toBe(1);
  keep.want(true);
  keep.want(false);
  keep.want(true);
  await device.grant();
  expect(device.calls.released).toBe(2);
  expect(device.pending()).toBe(1);
  await device.grant();
  device.calls.lost[0]!('hidden');
  device.calls.lost[1]!('hidden');
  expect(keep.state).toBe('held');
  // A hold the device let go before its grant was heard, from that earlier start, is asked again too.
  const early = manualLock();
  const again = new KeepScreenOn(early.lock, true);
  again.want(true);
  again.want(false);
  again.want(true);
  early.letGoBeforeGrant();
  await early.grant();
  expect(early.calls.released).toBe(1);
  expect(early.pending()).toBe(1);
  await early.grant();
  expect(again.state).toBe('held');
});

test('a request the page stopped wanting meanwhile is given back the moment it is granted', async () => {
  const device = manualLock();
  const keep = new KeepScreenOn(device.lock, true);
  keep.want(true);
  keep.want(false);
  await device.grant();
  expect(device.calls.released).toBe(1);
  expect(keep.state).toBe('off');
  // A refusal that comes after the page stopped wanting is no refusal to show: going to the background refuses too.
  keep.want(true);
  keep.want(false);
  await device.refuse();
  expect(keep.state).toBe('off');
});

test('the device letting go (the app in the background) is followed by a new hold on its return, not before', async () => {
  const device = manualLock();
  const keep = new KeepScreenOn(device.lock, true);
  keep.want(true);
  await device.grant();
  device.calls.lost[0]!('hidden');
  expect(keep.state).toBe('off');
  expect(device.pending()).toBe(0);
  // The page hid then came back with the work still running.
  keep.want(false);
  expect(device.calls.released).toBe(0);
  keep.want(true);
  expect(device.pending()).toBe(1);
  await device.grant();
  expect(keep.state).toBe('held');
  // Battery saver turned on with the page in sight: the device takes the hold back, the switch says so, nothing asks in a loop.
  device.calls.lost[1]!('taken');
  expect(keep.state).toBe('refused');
  for (let i = 0; i < 20; i++) keep.want(true);
  expect(device.pending()).toBe(0);
});

test('a hold the device let go before its grant was heard is not counted as held, and is asked again on the next start', async () => {
  let lost: (why: ScreenLoss) => void = () => {};
  let released = 0;
  const lock: ScreenLock = { acquire: async (onLost) => { lost = onLost; onLost('hidden'); return () => { released++; }; } };
  const keep = new KeepScreenOn(lock, true);
  keep.want(true);
  await Promise.resolve(); await Promise.resolve();
  expect(keep.state).toBe('off');
  expect(released).toBe(1);
  // A late duplicate from that hold changes nothing.
  lost('hidden');
  keep.want(false);
  keep.want(true);
  await Promise.resolve(); await Promise.resolve();
  expect(released).toBe(2);
});

test('without a lock on this device the switch is unavailable and nothing is asked', () => {
  const keep = new KeepScreenOn(null, true);
  expect(keep.available).toBe(false);
  keep.want(true);
  expect(keep.state).toBe('off');
});

test('the open conversation works while its turn runs or queues, its wake is due, or a child of it works', () => {
  expect(conversationWorks(null, null)).toBe(false);
  expect(conversationWorks({ status: 'running' }, null)).toBe(true);
  expect(conversationWorks({ status: 'queued' }, null)).toBe(true);
  // A card waiting for the user, or a child that only asks: the user's turn, the screen may sleep.
  expect(conversationWorks({ status: 'waiting' }, null)).toBe(false);
  expect(conversationWorks({ status: 'idle' }, { count: 0, asking: 1, since: null })).toBe(false);
  expect(conversationWorks({ status: 'idle' }, { count: 2, asking: 0, since: 1 })).toBe(true);
  expect(conversationWorks({ status: 'idle', backgroundWait: { state: 'waiting', since: 1 } } as never, null)).toBe(true);
  expect(conversationWorks({ status: 'idle' }, null)).toBe(false);
  expect(conversationWorks({ status: 'error' }, null)).toBe(false);
  // Children as the core counts them: one stopped on a card is the user's turn; one that asks while it runs still works.
  const child = (status: ThreadSummary['status'], openQuestions = 0) => ({ id: `c-${status}-${openQuestions}`, parentThreadId: 'parent', archived: false, status, openQuestions, runningSince: 1 }) as unknown as ThreadSummary;
  const stopped = workingChildren([child('waiting')]).get('parent' as ThreadId)!;
  expect(stopped).toMatchObject({ count: 1, asking: 1, blocked: 1 });
  expect(conversationWorks({ status: 'idle' }, stopped)).toBe(false);
  const asksWhileRunning = workingChildren([child('running', 1)]).get('parent' as ThreadId)!;
  expect(asksWhileRunning).toMatchObject({ count: 1, asking: 1, blocked: 0 });
  expect(conversationWorks({ status: 'idle' }, asksWhileRunning)).toBe(true);
  // A PR wait stays visible but does not keep the screen lit, even across machines.
  const watching = child('idle');
  watching.pullRequestWatches = [{ url: 'https://github.com/example/app/pull/7', repository: 'example/app', number: 7, since: 1, paused: null, seen: null }];
  const waits = workingChildren([watching]).get('parent' as ThreadId)!;
  expect(waits.count).toBe(1);
  expect(conversationWorks({ status: 'idle' }, waits)).toBe(false);
  expect(conversationWorks({ status: 'idle' }, mergeWorkingChildren(stopped, waits))).toBe(false);
  expect(conversationWorks({ status: 'idle' }, mergeWorkingChildren(asksWhileRunning, waits))).toBe(true);
  // One working beside one stopped, across machines: still work.
  expect(conversationWorks({ status: 'idle' }, mergeWorkingChildren(stopped, workingChildren([child('running')]).get('parent' as ThreadId)!))).toBe(true);
  // An older core's report has no `blocked`: its children count as working.
  expect(conversationWorks({ status: 'idle' }, { count: 1, asking: 1, since: 1 })).toBe(true);
  // The Store's merged local and remote children of the open conversation are the ones read.
  const subagents = vi.fn((id: string) => id === 'parent' ? { count: 1, asking: 0, since: 1 } : null);
  expect(openConversationWorks({ openThread: { id: 'parent' as never, status: 'idle' }, subagents })).toBe(true);
  expect(subagents).toHaveBeenCalledWith('parent');
  expect(openConversationWorks({ openThread: { id: 'other' as never, status: 'idle' }, subagents })).toBe(false);
  expect(openConversationWorks({ openThread: null, subagents })).toBe(false);
});

test('the Android app holds the window flag through its main-frame port, and lets it go', async () => {
  const postMessage = vi.fn();
  const release = await androidScreenLock({ postMessage }).acquire(() => {});
  expect(postMessage).toHaveBeenLastCalledWith('on');
  release();
  expect(postMessage).toHaveBeenLastCalledWith('off');
});

test('a reloaded page clears the flag the page before it left on, since the window outlives it', async () => {
  const postMessage = vi.fn();
  const lock = androidScreenLock({ postMessage });
  // Once, before this page asks for anything: the flag is the window's, not the page's.
  expect(postMessage.mock.calls).toEqual([['off']]);
  await lock.acquire(() => {});
  expect(postMessage.mock.calls).toEqual([['off'], ['on']]);
});

test('a web lock reports the browser letting it go, but not its own release', async () => {
  const sentinels: EventTarget[] = [];
  const wakeLock = {
    request: vi.fn(async () => {
      const sentinel = Object.assign(new EventTarget(), { released: false, type: 'screen', release: vi.fn(async () => { sentinel.dispatchEvent(new Event('release')); }) });
      sentinels.push(sentinel);
      return sentinel;
    })
  };
  const lost = vi.fn();
  const lock = webScreenLock(wakeLock as unknown as WakeLock);
  const release = await lock.acquire(lost);
  expect(wakeLock.request).toHaveBeenCalledWith('screen');
  release();
  await Promise.resolve();
  expect(lost).not.toHaveBeenCalled();
  await lock.acquire(lost);
  // The page went hidden: the browser let go by itself.
  const hidden = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  sentinels[1]!.dispatchEvent(new Event('release'));
  hidden.mockRestore();
  expect(lost).toHaveBeenLastCalledWith('hidden');
  // The system took it back from a page in sight.
  await lock.acquire(lost);
  sentinels[2]!.dispatchEvent(new Event('release'));
  expect(lost).toHaveBeenLastCalledWith('taken');
  expect(lost).toHaveBeenCalledTimes(2);
  // A refusal reaches the caller as a rejection.
  wakeLock.request.mockRejectedValueOnce(new DOMException('battery saver', 'NotAllowedError'));
  await expect(lock.acquire(lost)).rejects.toThrow('battery saver');
  flushSync();
});

test('a page element the browser shows full screen, as a video by its own button, covers the chat until it leaves', () => {
  const stop = coverOnFullscreen();
  const video = document.body.appendChild(document.createElement('video'));
  let shown: Element | null = null;
  const descriptor = Object.getOwnPropertyDescriptor(Document.prototype, 'fullscreenElement');
  Object.defineProperty(document, 'fullscreenElement', { configurable: true, get: () => shown });
  try {
    shown = video;
    document.dispatchEvent(new Event('fullscreenchange'));
    expect(chatCovers.open).toBe(1);
    shown = null;
    document.dispatchEvent(new Event('fullscreenchange'));
    expect(chatCovers.open).toBe(0);
    // Safari on an iPhone plays it full screen through its own events, which do not bubble.
    video.dispatchEvent(new Event('webkitbeginfullscreen'));
    expect(chatCovers.open).toBe(1);
    video.dispatchEvent(new Event('webkitendfullscreen'));
    expect(chatCovers.open).toBe(0);
    shown = video;
    document.dispatchEvent(new Event('fullscreenchange'));
  } finally {
    stop();
    delete (document as { fullscreenElement?: unknown }).fullscreenElement;
    if (descriptor) Object.defineProperty(Document.prototype, 'fullscreenElement', descriptor);
    video.remove();
  }
  expect(chatCovers.open).toBe(0);
});
