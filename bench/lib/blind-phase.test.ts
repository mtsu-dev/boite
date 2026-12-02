import { expect, test } from 'bun:test';
import { answerOf, blindPhaseMissing, entryScript, navigated, openRequest } from './blind-phase.ts';

const entry = 'assets/index-CBY-qMOI.js';
const reached = { documentStatus: 200, scripts: new Set([entry, 'assets/24BXRY42-BxyUl1yD.js']), listed: true, openAnswer: 'ok' as const };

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
  expect(blindPhaseMissing('cold', { ...reached, listed: false, openAnswer: null }, entry)).toBe('the core never sent the conversation list');
  // A cold page does not open the conversation; an open one must, and the core must have answered.
  expect(blindPhaseMissing('cold', { ...reached, openAnswer: null }, entry)).toBeNull();
  expect(blindPhaseMissing('open', { ...reached, openAnswer: null }, entry)).toBe('the page never opened the conversation (threads.get with open), or the core never answered');
  expect(blindPhaseMissing('open', { ...reached, openAnswer: 'error' }, entry)).toBe('the core refused to open the conversation');
});

test('the entry script comes from the bundle index, and only an answered opening of the thread counts', () => {
  expect(entryScript('<head><script type="module" crossorigin src="./assets/index-CBY-qMOI.js"></script></head>')).toBe(entry);
  expect(() => entryScript('<head></head>')).toThrow('index.html starts no module script');
  expect(openRequest('{"jsonrpc":"2.0","id":23,"method":"threads.get","params":{"threadId":"thr_a","sync":true,"open":{"requests":true}}}', 'thr_a')).toBe(23);
  // The idle preload reads a thread's page without opening it.
  expect(openRequest('{"jsonrpc":"2.0","id":19,"method":"threads.get","params":{"threadId":"thr_a","sync":true}}', 'thr_a')).toBeNull();
  expect(openRequest('{"jsonrpc":"2.0","id":25,"method":"threads.pullRequest","params":{"threadId":"thr_a"}}', 'thr_a')).toBeNull();
  expect(openRequest('{"jsonrpc":"2.0","id":23,"method":"threads.get","params":{"threadId":"thr_b","open":{}}}', 'thr_a')).toBeNull();
  expect(openRequest('not json', 'thr_a')).toBeNull();
  expect(answerOf('{"jsonrpc":"2.0","id":23,"result":{"id":"thr_a"}}', 23)).toBe('ok');
  expect(answerOf('{"jsonrpc":"2.0","id":23,"error":{"code":-32001,"message":"gone"}}', 23)).toBe('error');
  expect(answerOf('{"jsonrpc":"2.0","id":24,"result":{}}', 23)).toBeNull();
  expect(answerOf('{"jsonrpc":"2.0","method":"thread.updated","params":{"id":23}}', 23)).toBeNull();
  // A long page leaves in slices behind a header; only a result is sliced.
  expect(answerOf('\u001e{"id":23,"bytes":5,"total":900000}\n{"jso', 23)).toBe('ok');
  expect(answerOf('\u001e{"id":24,"bytes":5,"total":900000}\n{"jso', 23)).toBeNull();
});
