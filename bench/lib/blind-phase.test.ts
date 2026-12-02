import { expect, test } from 'bun:test';
import { blindPhaseMissing, entryScript, frameOpens, navigated } from './blind-phase.ts';

const entry = 'assets/index-CBY-qMOI.js';
const reached = { documentStatus: 200, scripts: new Set([entry, 'assets/24BXRY42-BxyUl1yD.js']), listed: true, opened: true };

test('a failed navigation stops the bench instead of measuring the error page', () => {
  expect(() => navigated({ frameId: 'F', errorText: 'net::ERR_CONNECTION_REFUSED' }, 'http://127.0.0.1:1/')).toThrow('http://127.0.0.1:1/: net::ERR_CONNECTION_REFUSED');
  expect(() => navigated({ frameId: 'F', loaderId: 'L' }, 'http://127.0.0.1:1/')).not.toThrow();
});

test('a page measured blind counts only once it reached its phase', () => {
  expect(blindPhaseMissing('cold', reached, entry)).toBeNull();
  expect(blindPhaseMissing('open', reached, entry)).toBeNull();
  expect(blindPhaseMissing('cold', { ...reached, documentStatus: null }, entry)).toBe('the app document never answered');
  expect(blindPhaseMissing('cold', { ...reached, documentStatus: 502 }, entry)).toBe('the app document answered 502');
  expect(blindPhaseMissing('cold', { ...reached, scripts: new Set<string>() }, entry)).toBe(`the entry script ${entry} was never fetched`);
  expect(blindPhaseMissing('cold', { ...reached, listed: false, opened: false }, entry)).toBe('the core never sent the conversation list');
  // A cold page does not open the conversation; an open one must.
  expect(blindPhaseMissing('cold', { ...reached, opened: false }, entry)).toBeNull();
  expect(blindPhaseMissing('open', { ...reached, opened: false }, entry)).toBe('the page never asked the core for the conversation (threads.get)');
});

test('the entry script comes from the bundle index, and only threads.get for the thread opens it', () => {
  expect(entryScript('<head><script type="module" crossorigin src="./assets/index-CBY-qMOI.js"></script></head>')).toBe(entry);
  expect(() => entryScript('<head></head>')).toThrow('index.html starts no module script');
  expect(frameOpens('{"jsonrpc":"2.0","id":23,"method":"threads.get","params":{"threadId":"thr_a","sync":true}}', 'thr_a')).toBe(true);
  expect(frameOpens('{"jsonrpc":"2.0","id":25,"method":"threads.pullRequest","params":{"threadId":"thr_a"}}', 'thr_a')).toBe(false);
  expect(frameOpens('{"jsonrpc":"2.0","id":23,"method":"threads.get","params":{"threadId":"thr_b"}}', 'thr_a')).toBe(false);
  expect(frameOpens('not json', 'thr_a')).toBe(false);
});
