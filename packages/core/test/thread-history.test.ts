import { expect, test } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { deflateSync } from 'node:zlib';
import { BINARY_PATCH_VERIFY_BUDGET, checkGitBinaryHunk, extractToolPatches, INITIAL_MESSAGE_PAGE, INITIAL_PAGE_BYTES, READING_PAGE_BYTES, MESSAGE_PAGE_MAX_BYTES, MESSAGE_SENT_MAX_BYTES, RPC_MAX_FRAME_BYTES, type Message } from '@boite/contracts';
import { echoThread, startTestCore } from './harness';
import { thrown } from './settle.ts';

test('a saved reading position shares one byte budget across both halves and keeps every history cursor', async () => {
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const text = '\n'.repeat(2 * 1024 * 1024);
    const ids = Array.from({ length: 12 }, (_, index) => `heavy-${index}`);
    harness.core.journal.append({ type: 'message.started', threadId, version: 1, payload: {} }, () => {
      for (const [index, id] of ids.entries()) harness.core.journal.putMessage({
        id, threadId, turnId: 'history-turn', role: 'assistant', state: 'complete', createdAt: index,
        parts: [{ type: 'text', text }],
      });
    });
    const options = { compactToolParts: true, limit: 6 };
    const opened = await client.call('threads.get', { threadId, around: 'heavy-5', ...options, open: {} });
    expect(opened.messages.some(message => message.id === 'heavy-5')).toBe(true);
    expect(Buffer.byteLength(JSON.stringify(opened.messages))).toBeLessThanOrEqual(MESSAGE_PAGE_MAX_BYTES);
    expect(opened.messagesBefore).not.toBeNull();
    expect(opened.messagesAfter).toBeDefined();
    const complete = (messages: Message[]) => {
      for (const message of messages) expect(message.parts[0]).toEqual({ type: 'text', text });
    };
    complete(opened.messages);
    const walked = opened.messages.map(message => message.id);
    let pages = 0;
    for (let before = opened.messagesBefore; before;) {
      const page = await client.call('messages.list', { threadId, before, ...options });
      expect(page.messages.length).toBeGreaterThan(0);
      complete(page.messages);
      expect(page.before).not.toBe(before);
      expect(++pages).toBeLessThan(ids.length);
      walked.unshift(...page.messages.map(message => message.id));
      before = page.before;
    }
    for (let after = opened.messagesAfter; after;) {
      const page = await client.call('messages.list', { threadId, after, ...options });
      expect(page.messages.length).toBeGreaterThan(0);
      complete(page.messages);
      expect(page.after).not.toBe(after);
      expect(++pages).toBeLessThan(ids.length);
      walked.push(...page.messages.map(message => message.id));
      after = page.after ?? undefined;
    }
    expect(walked).toEqual(ids);
    expect(harness.core.journal.getMessage('heavy-5')!.parts[0]).toEqual({ type: 'text', text });

    // Ordinary pages allow one legal message above 12 MiB. A centred page
    // must keep that anchor alone rather than dropping it or adding a neighbour.
    const singleThread = await echoThread(harness, client);
    const largeText = 'x'.repeat(13 * 1024 * 1024);
    harness.core.journal.append({ type: 'message.started', threadId: singleThread.threadId, version: 1, payload: {} }, () => {
      for (let index = 0; index < 12; index++) harness.core.journal.putMessage({
        id: `single-${index}`, threadId: singleThread.threadId, turnId: 'single-turn', role: 'assistant', state: 'complete', createdAt: index,
        parts: [{ type: 'text', text: index === 5 ? largeText : 'neighbour' }],
      });
    });
    const single = await client.call('threads.get', { threadId: singleThread.threadId, around: 'single-5', limit: 6 });
    expect(single.messages.map(message => message.id)).toEqual(['single-5']);
    expect(single.messagesBefore).toBe('single-5');
    expect(single.messagesAfter).toBe('single-5');
    expect(single.messages[0]!.parts[0]).toEqual({ type: 'text', text: largeText });
    const bytes = Buffer.byteLength(JSON.stringify(single.messages));
    expect(bytes).toBeGreaterThan(MESSAGE_PAGE_MAX_BYTES);
    expect(bytes).toBeLessThan(RPC_MAX_FRAME_BYTES);
  } finally { await harness.stop(); }
});

test('a compact first page keeps complete history and retrieves tool output on demand over RPC', async () => {
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const output = 'command output\n'.repeat(160_000);
    harness.core.journal.append({ type: 'message.started', threadId, version: 1, payload: {} }, () => {
      for (let index = 0; index < 150; index++) {
        const message: Message = { id: `history-${index}`, threadId, turnId: 'history-turn', role: 'assistant', state: 'complete', createdAt: index,
          parts: index === 149 ? [{ type: 'tool', toolId: 'big', name: 'Bash', input: { command: 'report' }, output, status: 'done' }] : [{ type: 'text', text: `Message ${index}` }] };
        harness.core.journal.putMessage(message);
      }
    });
    const page = await client.call('threads.get', { threadId, limit: INITIAL_MESSAGE_PAGE, compactTools: true });
    expect(page.messages).toHaveLength(40);
    expect(page.messagesBefore).toBe('history-110');
    // A folded card that succeeded reads none of its output.
    expect(page.messages.at(-1)!.parts[0]).toMatchObject({ outputDeferred: true, output: '' });
    expect(JSON.stringify(page).length).toBeLessThan(20_000);
    expect(await client.call('messages.toolOutput', { threadId, messageId: 'history-149', toolId: 'big' })).toEqual({ output });
    const older = await client.call('messages.list', { threadId, before: page.messagesBefore!, compactTools: true });
    expect(older.messages).toHaveLength(110);
    expect(older.before).toBeNull();
    // The journal and callers that did not request a preview retain the complete output.
    const complete = await client.call('threads.get', { threadId });
    expect(complete.messages).toHaveLength(120);
    expect(complete.messages.at(-1)!.parts[0]).toMatchObject({ output });
    expect(harness.core.journal.getMessage('history-149')!.parts[0]).not.toHaveProperty('outputDeferred');
    const other = await echoThread(harness, client);
    expect(await thrown(client.call('messages.toolOutput', { threadId: other.threadId, messageId: 'history-149', toolId: 'big' }))).toThrow('not a message of thread');
    expect(await thrown(client.call('messages.toolOutput', { threadId, messageId: 'history-149', toolId: 'missing' }))).toThrow('not a tool of message');
  } finally { await harness.stop(); }
});

test('a first page holds about a screen: successful outputs stay on the core, the byte budget cuts the page, live calls stay whole', async () => {
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    // Turns of 30 commands with a few kilobytes of output each, none past 16 KiB:
    // forty of them weighed megabytes before, for one screen of folded runs.
    const output = 'line of command output\n'.repeat(200);
    const run = (turn: number) => Array.from({ length: 30 }, (_, index) => ({ type: 'tool' as const, toolId: `cmd-${turn}-${index}`, name: 'Bash', input: { command: `step ${index}` }, output, status: 'done' as const }));
    harness.core.journal.append({ type: 'message.started', threadId, version: 1, payload: {} }, () => {
      for (let index = 0; index < 40; index++) {
        harness.core.journal.putMessage({ id: `turn-${index}`, threadId, turnId: 'runs', role: 'assistant', state: 'complete', createdAt: index,
          parts: [...run(index), { type: 'tool', toolId: `failed-${index}`, name: 'Bash', input: { command: 'bun test' }, output, status: 'error' }, { type: 'text', text: `Answer ${index}` }] });
      }
    });
    const light = { compactTools: true, compactToolParts: true } as const;
    const whole = await client.call('threads.get', { threadId, limit: INITIAL_MESSAGE_PAGE, ...light });
    expect(whole.messages).toHaveLength(40);
    expect(whole.messages[0]!.parts[0]).toMatchObject({ output: '', outputDeferred: true });
    // A failed call keeps the output its opened card reads the error from.
    expect(whole.messages[0]!.parts[30]).toMatchObject({ output, status: 'error' });
    expect(whole.messages[0]!.parts[30]).not.toHaveProperty('outputDeferred');

    const page = await client.call('threads.get', { threadId, limit: INITIAL_MESSAGE_PAGE, maxBytes: INITIAL_PAGE_BYTES, ...light });
    expect(Buffer.byteLength(JSON.stringify(page.messages))).toBeLessThanOrEqual(INITIAL_PAGE_BYTES);
    expect(page.messages.length).toBeGreaterThan(1);
    expect(page.messages.length).toBeLessThan(40);
    expect(page.messages.at(-1)!.id).toBe('turn-39');
    expect(page.messagesBefore).toBe(page.messages[0]!.id);
    // The pages above it walk back to the first message with no gap.
    const ids = page.messages.map(message => message.id);
    for (let before = page.messagesBefore; before;) {
      const older = await client.call('messages.list', { threadId, before, maxBytes: READING_PAGE_BYTES, ...light });
      expect(Buffer.byteLength(JSON.stringify(older.messages))).toBeLessThanOrEqual(READING_PAGE_BYTES);
      ids.unshift(...older.messages.map(message => message.id));
      before = older.before;
    }
    expect(ids).toEqual(Array.from({ length: 40 }, (_, index) => `turn-${index}`));
    // One message above the budget still comes, so paging advances; a resume tail is never cut.
    expect((await client.call('threads.get', { threadId, maxBytes: 1, ...light })).messages.map(message => message.id)).toEqual(['turn-39']);
    const tail = await client.call('threads.get', { threadId, after: 'turn-20', maxBytes: 1, ...light });
    expect(tail.messagesFrom).toBe('turn-20');
    expect(tail.messages).toHaveLength(20);
    expect(await thrown(client.call('threads.get', { threadId, maxBytes: 0 }))).toThrow('threads.get.maxBytes');
    expect(await thrown(client.call('messages.list', { threadId, before: 'turn-39', maxBytes: 1.5 }))).toThrow('messages.list.maxBytes');
    // Opening the card brings the whole call back.
    expect((await client.call('messages.toolPart', { threadId, messageId: 'turn-39', toolId: 'cmd-39-0' })).part).toMatchObject({ output });

    // A call that finishes while the thread is open keeps its output: a card open on it keeps what it showed.
    await client.call('threads.get', { threadId, limit: 1, ...light, open: {} });
    const live = client.next('message.part', event => event.messageId === 'turn-39');
    harness.core.bus.emit('message.part', { threadId, messageId: 'turn-39', partIndex: 0, part: run(39)[0]! });
    expect((await live).part).toMatchObject({ output });
  } finally { await harness.stop(); }
});

test('a message whose stored tool outputs exceed one frame opens compacted and refuses only an uncompacted read', async () => {
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    // Claude's Read of a screenshot stores the image block as base64 JSON text.
    const image = JSON.stringify({ type: 'image', source: { type: 'base64', data: 'A'.repeat(600_000) } });
    const tools = Array.from({ length: 30 }, (_, index) => ({ type: 'tool' as const, toolId: `read-${index}`, name: 'Read', input: { file_path: `shot-${index}.png` }, output: image, status: 'done' as const }));
    harness.core.journal.append({ type: 'message.started', threadId, version: 1, payload: {} }, () => {
      for (const [index, id] of ['before-images', 'images', 'after-images'].entries()) {
        harness.core.journal.putMessage({ id, threadId, turnId: 'images-turn', role: 'assistant', state: 'complete', createdAt: index,
          parts: id === 'images' ? tools : [{ type: 'text', text: id }] });
      }
    });
    expect(Buffer.byteLength(JSON.stringify(harness.core.journal.getMessage('images')))).toBeGreaterThan(RPC_MAX_FRAME_BYTES);
    const opened = await client.call('threads.get', { threadId, limit: INITIAL_MESSAGE_PAGE, compactTools: true });
    expect(opened.messages.map(message => message.id).slice(-3)).toEqual(['before-images', 'images', 'after-images']);
    expect(opened.messages.at(-2)!.parts[0]).toMatchObject({ outputDeferred: true, output: '' });
    const newest = await client.call('threads.get', { threadId, limit: 1, compactTools: true });
    const older = await client.call('messages.list', { threadId, before: newest.messagesBefore!, compactTools: true });
    expect(older.messages.map(message => message.id).slice(-2)).toEqual(['before-images', 'images']);
    const resumed = await client.call('threads.get', { threadId, after: 'images', compactTools: true });
    expect(resumed.messagesFrom).toBe('images');
    expect(resumed.messages.map(message => message.id)).toEqual(['images', 'after-images']);
    expect(await client.call('messages.toolOutput', { threadId, messageId: 'images', toolId: 'read-29' })).toEqual({ output: image });
    expect(await thrown(client.call('messages.list', { threadId, before: 'after-images' }))).toThrow('message images is');
  } finally { await harness.stop(); }
});

/** Calls that each wrote a whole file: it is in the input of the call, and its diff carries it again. */
function heavyWrites(count: number) {
  const file = 'generated line\n'.repeat(400_000);
  return Array.from({ length: count }, (_, index) => ({ type: 'tool' as const, toolId: `write-${index}`, name: 'Write', status: 'done' as const,
    input: { file_path: `out-${index}.txt`, content: file }, output: 'written',
    documents: [{ kind: 'diff' as const, path: `out-${index}.txt`, oldText: '', newText: file }] }));
}

test('no message keeps a thread from opening: heavy inputs, documents and texts are deferred or cut, and live parts follow', async () => {
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const writes = heavyWrites(4);
    // Calls under every per-call threshold whose inputs alone still outweigh a message's budget;
    // their outputs fold away whatever their length.
    const many = Array.from({ length: 600 }, (_, index) => ({ type: 'tool' as const, toolId: `grep-${index}`, name: 'Grep', status: 'done' as const,
      input: { pattern: `p${index}`, note: 'n'.repeat(15_000) }, output: 'o'.repeat(300) }));
    const parts: Record<string, Message['parts']> = { writes, many, prose: [{ type: 'text', text: 'é'.repeat(9_000_000) }], last: [{ type: 'text', text: 'last' }] };
    harness.core.journal.append({ type: 'message.started', threadId, version: 1, payload: {} }, () => {
      for (const [index, id] of Object.keys(parts).entries()) {
        harness.core.journal.putMessage({ id, threadId, turnId: 'heavy-turn', role: 'assistant', state: 'complete', createdAt: index, parts: parts[id]! });
      }
    });
    expect(Buffer.byteLength(JSON.stringify(harness.core.journal.getMessage('writes')))).toBeGreaterThan(2 * RPC_MAX_FRAME_BYTES);
    // Before `compactToolParts`, the whole thread failed on the first heavy message.
    expect(await thrown(client.call('threads.get', { threadId, compactTools: true }))).toThrow('message ');

    const light = { compactTools: true, compactToolParts: true } as const;
    const opened = await client.call('threads.get', { threadId, limit: 1, ...light, open: {} });
    const pages = [opened.messages];
    for (let before = opened.messagesBefore; before;) {
      const page = await client.call('messages.list', { threadId, before, limit: 1, ...light });
      pages.unshift(page.messages);
      before = page.before;
    }
    const sent = pages.flat();
    expect(sent.map(message => message.id).slice(-4)).toEqual(['writes', 'many', 'prose', 'last']);
    for (const message of sent) expect(Buffer.byteLength(JSON.stringify(message))).toBeLessThan(MESSAGE_SENT_MAX_BYTES);
    const write = sent.find(message => message.id === 'writes')!.parts[0]!;
    expect(write).toMatchObject({ inputDeferred: true, documentsDeferred: true, documents: [{ kind: 'diff', path: 'out-0.txt', oldText: '', newText: '' }] });
    expect(write.type === 'tool' && (write.input as { file_path: string }).file_path).toBe('out-0.txt');
    // Each call alone was light: only the message's total deferred them.
    expect(sent.find(message => message.id === 'many')!.parts.every(part => part.type === 'tool' && part.outputDeferred && part.inputDeferred)).toBe(true);
    const prose = sent.find(message => message.id === 'prose')!.parts[0]!;
    expect(prose.type === 'text' && prose.omitted! > 0 && prose.text.length + prose.omitted! === 9_000_000).toBe(true);
    // Two bytes a character: about half of the 18 MB fits, not none of it.
    expect(prose.type === 'text' && prose.text.length).toBeGreaterThan(3_500_000);

    const full = await client.call('messages.toolPart', { threadId, messageId: 'writes', toolId: 'write-3' });
    expect(full.part).toMatchObject({ input: writes[3]!.input, documents: [{ newText: writes[3]!.input.content }], output: 'written' });
    expect(full.part).not.toHaveProperty('inputDeferred');
    expect(await thrown(client.call('messages.toolPart', { threadId, messageId: 'writes', toolId: 'missing' }))).toThrow('not a tool of message');

    // A call that finishes while the thread is open reaches this socket the same way.
    const live = client.next('message.part', event => event.messageId === 'last');
    harness.core.bus.emit('message.part', { threadId, messageId: 'last', partIndex: 1, part: writes[0]! });
    expect((await live).part).toMatchObject({ inputDeferred: true, documentsDeferred: true });
  } finally { await harness.stop(); }
});

test('fullText returns complete prose up to RPC_MAX_FRAME_BYTES while keeping heavy tool parts deferred', async () => {
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const light = { compactTools: true, compactToolParts: true } as const;
    const mixedText = 'x'.repeat(9_000_000);
    const mixedPos = harness.core.journal.listMessages(threadId).length;
    harness.core.journal.putMessage({
      id: 'mixed', threadId, turnId: 'heavy-turn', role: 'assistant', state: 'complete', createdAt: 99,
      parts: [{ type: 'text', text: mixedText }, ...heavyWrites(1)],
    });
    const previewMixed = await client.call('messages.list', { threadId, from: mixedPos, limit: 1, ...light });
    expect(previewMixed.messages[0]?.parts[0]).toMatchObject({ type: 'text', omitted: expect.any(Number) });
    expect(await thrown(client.call('messages.list', { threadId, from: mixedPos, limit: 1, compactTools: true, compactToolParts: false }))).toThrow('message mixed');
    const fullMixed = await client.call('messages.list', { threadId, from: mixedPos, limit: 1, ...light, fullText: true });
    expect(fullMixed.messages[0]?.parts[0]).toEqual({ type: 'text', text: mixedText });
    expect(fullMixed.messages[0]?.parts[1]).toMatchObject({ type: 'tool', inputDeferred: true, documentsDeferred: true });
  } finally { await harness.stop(); }
});

test('messages.toolPart with diffsOnly and messages.list with omitThinking keep oversized unrelated payloads off the wire', async () => {
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const hugeOutput = 'log line\n'.repeat(1_900_000);
    const halfHuge = 'log line\n'.repeat(950_000);
    const patch = '--- auth.ts\n+++ auth.ts\n@@ -1 +1 @@\n-old\n+new';
    const cmdPatch = '*** Begin Patch\n*** Add File: notes.txt\n+note\n*** End Patch';
    const bigProse = 'a'.repeat(9_000_000);
    const bigThought = 't'.repeat(9_000_000);
    const basePos = harness.core.journal.listMessages(threadId).length;
    harness.core.journal.append({ type: 'message.started', threadId, version: 1, payload: {} }, () => {
      harness.core.journal.putMessage({
        id: 'huge-tools', threadId, turnId: 'heavy-turn', role: 'assistant', state: 'complete', createdAt: 100,
        parts: [
          { type: 'tool', toolId: 'huge-read', name: 'Read', status: 'done', input: { file_path: 'big.log' }, output: hugeOutput,
            documents: [{ kind: 'markdown', title: 'Notes', text: 'extra note' }] },
          { type: 'tool', toolId: 'huge-bash-diff', name: 'Bash', status: 'done', input: { command: `echo hi\n${cmdPatch}\necho bye`, extra: 'drop me' }, output: `${halfHuge}\n${patch}\n${halfHuge}` },
          { type: 'tool', toolId: 'real-edit', name: 'Edit', status: 'done', input: { file_path: 'auth.ts', old_string: 'old', new_string: 'new' }, output: 'ok',
            documents: [{ kind: 'diff', path: 'auth.ts', oldText: 'old\n', newText: 'new\n' }] },
          { type: 'tool', toolId: 'raw-edit', name: 'Edit', status: 'done', input: { file_path: 'raw.ts', old_string: 'before', new_string: 'after', note: 'drop me' }, output: 'ok' },
          { type: 'tool', toolId: 'raw-write', name: 'Write', status: 'done', input: { file_path: 'new.ts', content: 'export const x = 1;\n', note: 'drop me' }, output: 'ok' },
          { type: 'tool', toolId: 'custom-cmd', name: 'RunScript', status: 'done', input: { command: 'echo ok', path: 'notes.txt', content: 'not a write' }, output: 'ok' },
          { type: 'tool', toolId: 'codex-patch', name: 'ApplyPatch', status: 'done', input: { changes: [{ path: 'c.ts', kind: { type: 'update' }, diff: '@@ -1 +1 @@\n-a\n+b' }, { path: 'empty.txt', kind: { type: 'add' }, diff: '' }], meta: 'drop me' }, output: null },
        ],
      });
      harness.core.journal.putMessage({
        id: 'huge-thinking', threadId, turnId: 'heavy-turn', role: 'assistant', state: 'complete', createdAt: 101,
        parts: [{ type: 'thinking', text: bigThought }, { type: 'text', text: bigProse }],
      });
    });
    expect(await thrown(client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'huge-read' }))).toThrow(`exceeds ${RPC_MAX_FRAME_BYTES}`);
    expect(await thrown(client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'huge-read', diffsOnly: 'yes' as unknown as boolean }))).toThrow('diffsOnly');
    const strippedRead = await client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'huge-read', diffsOnly: true });
    expect(strippedRead.part).toMatchObject({ toolId: 'huge-read', input: null, output: null });
    expect(strippedRead.part.documents).toBeUndefined();
    const bashDiff = await client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'huge-bash-diff', diffsOnly: true });
    expect(bashDiff.part.output).toBe(patch);
    expect(bashDiff.part.input).toEqual({ command: cmdPatch });
    const editDiff = await client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'real-edit', diffsOnly: true });
    expect(editDiff.part.documents).toEqual([{ kind: 'diff', path: 'auth.ts', oldText: 'old\n', newText: 'new\n' }]);
    const rawEdit = await client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'raw-edit', diffsOnly: true });
    expect(rawEdit.part.input).toBeNull();
    expect(rawEdit.part.documents).toEqual([{ kind: 'diff', path: 'raw.ts', oldText: 'before', newText: 'after' }]);
    const rawWrite = await client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'raw-write', diffsOnly: true });
    expect(rawWrite.part.input).toBeNull();
    expect(rawWrite.part.documents).toEqual([{ kind: 'diff', path: 'new.ts', oldText: '', newText: 'export const x = 1;\n' }]);
    const customCmd = await client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'custom-cmd', diffsOnly: true });
    expect(customCmd.part).toMatchObject({ toolId: 'custom-cmd', input: null, output: null });
    expect(customCmd.part.documents).toBeUndefined();
    const codexPatch = await client.call('messages.toolPart', { threadId, messageId: 'huge-tools', toolId: 'codex-patch', diffsOnly: true });
    expect(codexPatch.part.input).toEqual({ changes: [{ path: 'c.ts', kind: { type: 'update' }, diff: '@@ -1 +1 @@\n-a\n+b' }, { path: 'empty.txt', kind: { type: 'add' }, diff: '' }] });

    const light = { compactTools: true, compactToolParts: true } as const;
    expect(await thrown(client.call('messages.list', { threadId, from: basePos + 1, limit: 1, ...light, fullText: true }))).toThrow('message huge-thinking');
    const proseOnly = await client.call('messages.list', { threadId, from: basePos + 1, limit: 1, ...light, fullText: true, omitThinking: true });
    expect(proseOnly.messages[0]?.parts[0]).toEqual({ type: 'thinking', text: '', omitted: bigThought.length });
    expect(proseOnly.messages[0]?.parts[1]).toEqual({ type: 'text', text: bigProse });

    // An active running tool call exceeding RPC_MAX_FRAME_BYTES blocks default page reads,
    // while omitTools: true (no tools) and omitTools: 'running' (diffs only) keep export working.
    harness.core.journal.putMessage({
      id: 'active-running', threadId, turnId: 'heavy-turn', role: 'assistant', state: 'streaming', createdAt: 102,
      parts: [
        { type: 'text', text: 'Still running' },
        { type: 'tool', toolId: 'huge-running', name: 'Bash', status: 'running', input: { command: 'tail -f' }, output: hugeOutput },
        { type: 'tool', toolId: 'done-edit', name: 'Edit', status: 'done', input: { file_path: 'a.ts', old_string: 'x', new_string: 'y' }, output: 'ok' },
      ],
    });
    expect(await thrown(client.call('threads.get', { threadId, limit: 1, ...light }))).toThrow('message active-running');
    expect(await thrown(client.call('threads.get', { threadId, limit: 1, ...light, omitTools: 'bad' as unknown as boolean }))).toThrow('omitTools');
    expect(await thrown(client.call('messages.list', { threadId, from: basePos + 1, limit: 1, fullText: 'yes' as unknown as boolean }))).toThrow('fullText');
    const withoutTools = await client.call('threads.get', { threadId, limit: 1, ...light, omitTools: true });
    expect(withoutTools.messages[0]?.parts).toEqual([{ type: 'text', text: 'Still running' }]);
    const withoutRunning = await client.call('threads.get', { threadId, limit: 1, ...light, omitTools: 'running' });
    expect(withoutRunning.messages[0]?.parts.map(part => part.type === 'tool' ? part.toolId : part.type)).toEqual(['text', 'done-edit']);

      // Real `git diff --binary` (literal and delta), CRLF-to-LF `git diff`, and Codex add/delete patches pass `git apply`.
      const repo = mkdtempSync(join(tmpdir(), 'boite-binpatch-'));
      try {
        const git = (args: string[], input?: string) => Bun.spawnSync(['git', '-c', 'core.autocrlf=false', ...args], {
          cwd: repo, stdin: input !== undefined ? new TextEncoder().encode(input) : undefined, stdout: 'pipe', stderr: 'pipe',
        });
        expect(git(['init', '-q']).exitCode).toBe(0);
        const deltaBase = new Uint8Array(2048);
        for (let i = 0; i < deltaBase.length; i++) deltaBase[i] = (i * 37 + (i >> 3)) & 0xff;
        writeFileSync(join(repo, 'logo.bin'), new Uint8Array([0, 1, 2, 3, 255, 10, 20, 30]));
        writeFileSync(join(repo, 'delta.bin'), deltaBase);
        writeFileSync(join(repo, 'win.txt'), 'alpha\r\nbeta\r\n');
        writeFileSync(join(repo, 'old.txt'), '@@ old heading\n');
        expect(git(['add', 'logo.bin', 'delta.bin', 'win.txt', 'old.txt']).exitCode).toBe(0);
        expect(git(['-c', 'user.name=Test', '-c', 'user.email=test@example.com', '-c', 'commit.gpgsign=false', 'commit', '-q', '-m', 'init']).exitCode).toBe(0);
        writeFileSync(join(repo, 'logo.bin'), new Uint8Array([0, 1, 2, 99, 255, 10, 20, 30, 40]));
        const deltaNext = new Uint8Array(deltaBase);
        deltaNext[1024] = (deltaNext[1024] ?? 0) ^ 0xff;
        writeFileSync(join(repo, 'delta.bin'), deltaNext);
        writeFileSync(join(repo, 'win.txt'), 'alpha\nbeta\n');
        const generatedBin = git(['diff', '--binary', '--', 'logo.bin']);
        const generatedDelta = git(['diff', '--binary', '--', 'delta.bin']);
        const generatedCrlf = git(['diff', '--', 'win.txt']);
        expect(generatedBin.exitCode).toBe(0);
        expect(generatedDelta.exitCode).toBe(0);
        expect(generatedCrlf.exitCode).toBe(0);
        const binaryDiff = generatedBin.stdout.toString();
        const deltaDiff = generatedDelta.stdout.toString();
        const crlfDiff = generatedCrlf.stdout.toString();
        expect(deltaDiff).toContain('\ndelta ');
        expect(git(['checkout', '--', 'logo.bin', 'delta.bin', 'win.txt']).exitCode).toBe(0);

        harness.core.journal.putMessage({
          id: 'bin-diff', threadId, turnId: 'heavy-turn', role: 'assistant', state: 'complete', createdAt: 103,
          parts: [
            { type: 'tool', toolId: 'bin-cmd', name: 'Bash', status: 'done', input: { command: 'git diff --binary' }, output: `log before\n${binaryDiff}log after\n` },
            { type: 'tool', toolId: 'bin-trimmed', name: 'Bash', status: 'done', input: { command: 'git diff --binary' }, output: `log before\n${binaryDiff.trimEnd()}` },
            { type: 'tool', toolId: 'delta-cmd', name: 'Bash', status: 'done', input: { command: 'git diff --binary' }, output: `log before\n${deltaDiff.trimEnd()}` },
            { type: 'tool', toolId: 'crlf-cmd', name: 'Bash', status: 'done', input: { command: 'git diff' }, output: `log before\n${crlfDiff}log after\n` },
          ],
        });
        for (const toolId of ['bin-cmd', 'bin-trimmed', 'delta-cmd']) {
          const projectedBin = await client.call('messages.toolPart', { threadId, messageId: 'bin-diff', toolId, diffsOnly: true });
          const extractedBin = extractToolPatches(projectedBin.part.output);
          expect(extractedBin.patches).toHaveLength(1);
          expect(extractedBin.unverified).toBeUndefined();
          expect(git(['apply', '--check'], extractedBin.patches[0]!).exitCode).toBe(0);
        }

        const projectedCrlf = await client.call('messages.toolPart', { threadId, messageId: 'bin-diff', toolId: 'crlf-cmd', diffsOnly: true });
        const extractedCrlf = extractToolPatches(projectedCrlf.part.output);
        expect(extractedCrlf.patches).toHaveLength(1);
        expect(extractedCrlf.patches[0]).toContain('-alpha\r\n-beta\r\n+alpha\n+beta');
        expect(git(['apply', '--check'], `${extractedCrlf.patches[0]!}\n`).exitCode).toBe(0);

        const codexDeletePatch = 'diff --git a/old.txt b/old.txt\ndeleted file mode 100644\n--- a/old.txt\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-@@ old heading\n';
        const codexAddPatch = 'diff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+@@ literal heading\n+body\n';
        expect(git(['apply'], codexDeletePatch).exitCode).toBe(0);
        expect(existsSync(join(repo, 'old.txt'))).toBe(false);
        expect(git(['apply'], codexAddPatch).exitCode).toBe(0);
        expect(readFileSync(join(repo, 'new.txt'), 'utf8')).toBe('@@ literal heading\nbody\n');
      } finally { rmSync(repo, { recursive: true, force: true }); }
  } finally { await harness.stop(); }
});

const GIT_BASE85 = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz!#$%&()*+-;<=>?@^_`{|}~';

function encodeGitBase85(data: Uint8Array): string[] {
  const lines: string[] = [];
  for (let offset = 0; offset < data.length; offset += 52) {
    const chunk = data.subarray(offset, Math.min(offset + 52, data.length));
    const prefix = chunk.length <= 26 ? String.fromCharCode(64 + chunk.length) : String.fromCharCode(96 + chunk.length - 26);
    let line = prefix;
    for (let i = 0; i < chunk.length; i += 4) {
      const acc = (((chunk[i] ?? 0) << 24) | ((chunk[i + 1] ?? 0) << 16) | ((chunk[i + 2] ?? 0) << 8) | (chunk[i + 3] ?? 0)) >>> 0;
      let v = acc;
      const digits = new Array<string>(5);
      for (let d = 4; d >= 0; d--) { digits[d] = GIT_BASE85[v % 85]!; v = Math.floor(v / 85); }
      line += digits.join('');
    }
    lines.push(line);
  }
  return lines;
}

function makeBinaryPatch(size: number, lines: readonly string[], terminated = true): string {
  return `diff --git a/blob.bin b/blob.bin\nindex 0000000..1111111 100644\nGIT binary patch\nliteral ${size}\n${lines.join('\n')}${terminated ? '\n\n' : ''}`;
}

test('checkGitBinaryHunk verifies stored, fixed, and dynamic zlib streams and bounds verification per call', () => {
  // literal 0 (empty payload)
  const emptyDeflated = deflateSync(new Uint8Array(0));
  expect(checkGitBinaryHunk(encodeGitBase85(emptyDeflated), 0, BINARY_PATCH_VERIFY_BUDGET)).toEqual({ status: 'valid', consumed: 0 });

  // btype === 0 (uncompressed stored block)
  const storedRaw = new TextEncoder().encode('stored block payload 0123456789');
  const storedDeflated = deflateSync(storedRaw, { level: 0 });
  expect((storedDeflated[2]! >> 1) & 3).toBe(0);
  expect(checkGitBinaryHunk(encodeGitBase85(storedDeflated), storedRaw.length, BINARY_PATCH_VERIFY_BUDGET)).toEqual({
    status: 'valid', consumed: storedRaw.length,
  });

  // btype === 1 (fixed Huffman)
  const fixedRaw = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
  const fixedDeflated = deflateSync(fixedRaw);
  expect((fixedDeflated[2]! >> 1) & 3).toBe(1);
  expect(checkGitBinaryHunk(encodeGitBase85(fixedDeflated), fixedRaw.length, BINARY_PATCH_VERIFY_BUDGET)).toEqual({
    status: 'valid', consumed: fixedRaw.length,
  });

  // btype === 2 (dynamic Huffman with LZ77 back-references and multi-line base85)
  const dynamicRaw = new TextEncoder().encode(
    Array.from({ length: 120 }, (_, i) => `row-${i.toString(36)}: alpha beta gamma delta ${i % 7} ${'xyz'.repeat((i % 5) + 1)}\n`).join(''),
  );
  const dynamicDeflated = deflateSync(dynamicRaw, { level: 9 });
  expect((dynamicDeflated[2]! >> 1) & 3).toBe(2);
  const dynamicLines = encodeGitBase85(dynamicDeflated);
  expect(dynamicLines.length).toBeGreaterThan(2);
  expect(checkGitBinaryHunk(dynamicLines, dynamicRaw.length, BINARY_PATCH_VERIFY_BUDGET)).toEqual({
    status: 'valid', consumed: dynamicRaw.length,
  });

  // Reject truncated stream, wrong size, and 1-bit Adler-32 corruption.
  expect(checkGitBinaryHunk(dynamicLines.slice(0, -1), dynamicRaw.length, BINARY_PATCH_VERIFY_BUDGET).status).toBe('invalid');
  expect(checkGitBinaryHunk(dynamicLines, dynamicRaw.length + 1, BINARY_PATCH_VERIFY_BUDGET).status).toBe('invalid');
  const corrupt = new Uint8Array(dynamicDeflated);
  corrupt[corrupt.length - 1] = (corrupt[corrupt.length - 1] ?? 0) ^ 1;
  expect(checkGitBinaryHunk(encodeGitBase85(corrupt), dynamicRaw.length, BINARY_PATCH_VERIFY_BUDGET).status).toBe('invalid');

  // Impossible deflate expansion ratio (> 1032:1) is rejected even above budget and even with a terminating blank line.
  const truncatedOverBudget = makeBinaryPatch(16 * 1024 * 1024 + 1, ['QcmZQzWJ><eB_gK*00=Yz$^ZZW'], true);
  expect(extractToolPatches(truncatedOverBudget).patches).toEqual([]);

  // Structurally valid >4 MiB hunks are marked unverified consistently whether terminated or EOF-trimmed,
  // and repeated 16 MiB blocks stay within a single bounded pass without inflating all of them.
  const sixteenMiB = 16 * 1024 * 1024;
  const sixteenMiBLines = encodeGitBase85(deflateSync(new Uint8Array(sixteenMiB)));
  expect(checkGitBinaryHunk(sixteenMiBLines, sixteenMiB, BINARY_PATCH_VERIFY_BUDGET)).toEqual({ status: 'unverified', consumed: 0 });
  const overTerminated = makeBinaryPatch(sixteenMiB, sixteenMiBLines, true);
  const overTrimmed = makeBinaryPatch(sixteenMiB, sixteenMiBLines, false);
  const resTerminated = extractToolPatches(overTerminated);
  const resTrimmed = extractToolPatches(overTrimmed);
  expect(resTerminated.patches).toEqual([overTerminated]);
  expect(resTerminated.unverified).toEqual([0]);
  expect(resTrimmed.patches).toEqual([overTrimmed]);
  expect(resTrimmed.unverified).toEqual([0]);

  const twentyBlocks = Array.from({ length: 20 }, () => overTerminated).join('');
  const resTwenty = extractToolPatches(twentyBlocks);
  expect(resTwenty.patches).toHaveLength(20);
  expect(resTwenty.unverified).toEqual(Array.from({ length: 20 }, (_, i) => i));

  // Cumulative budget across multiple verified hunks: first 3 MiB hunk is verified, second 3 MiB hunk exceeds remaining 1 MiB budget.
  const threeMiB = 3 * 1024 * 1024;
  const threeMiBPatch = makeBinaryPatch(threeMiB, encodeGitBase85(deflateSync(new Uint8Array(threeMiB))), true);
  const resTwo = extractToolPatches(`${threeMiBPatch}${threeMiBPatch}`);
  expect(resTwo.patches).toHaveLength(2);
  expect(resTwo.unverified).toEqual([1]);
});
