import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { symlinkSync, writeFileSync, rmSync, openSync, ftruncateSync, closeSync, readdirSync, utimesSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_ENV, ARTIFACT_MAX_BYTES, FILE_TICKET_TTL_MS, secretMask, viewAt, type Message } from '@boite/contracts';
import { Journal } from '../src/journal.ts';
import { FileTickets } from '../src/workdir.ts';
import { readArtifact } from '../src/artifacts.ts';
import { mediaPreviews } from '../src/journal/media-previews.ts';
import { pruneArtifactSnapshots } from '../src/artifact-retention.ts';
import { ARTIFACT_REFERENCES } from '../src/journal/artifact-references.ts';
import { connect, type CoreClient } from '../src/client.ts';
import { runCli } from '../src/cli.ts';
import { turnResult } from '../src/delegation/results.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let harness: TestCore;
let client: CoreClient;
let agent: CoreClient;
let threadId: string;
beforeEach(async () => {
  harness = await startTestCore(); client = await harness.connect();
  ({ threadId } = await echoThread(harness, client));
  agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
  await client.call('turns.start', { threadId, prompt: 'Prepare a deliverable' });
  await waitFor(() => harness.core.threads.require(threadId).status === 'idle');
});
afterEach(async () => { agent?.close(); await harness?.stop(); });

const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64');

test('standalone project images in a completed answer survive source removal without attach', async () => {
  const dir = join(harness.dataDir, 'shots');
  mkdirSync(dir);
  const a = join(dir, 'a.png');
  writeFileSync(a, png);
  writeFileSync(join(dir, 'b copy.png'), png);
  const prompt = [
    'Screens', '', `![A](${a})`, '', '![Again](./shots/a.png)', '',
    '![B](<shots/b copy.png>)', '', '![](shots/b%20copy.png)',
  ].join('\n');
  const turn = await client.call('turns.start', { threadId, prompt });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  rmSync(dir, { recursive: true });
  const { messages } = await client.call('threads.get', { threadId });
  const images = messages.filter(m => m.turnId === turn.id && m.role === 'assistant')
    .flatMap(m => m.parts).filter(p => p.type === 'file' || p.type === 'artifact');
  expect(images.map(p => p.source)).toEqual(['shots/a.png', 'shots/b copy.png']);
  const cards = messages.filter(m => m.turnId === turn.id);
  const aCard = viewAt(cards, a);
  expect(aCard?.parts[0]).toBe(images[0]!);
  expect(viewAt(cards, './shots/a.png')).toBe(aCard);
  expect(viewAt(cards, join(harness.dataDir, 'missing/shots/a.png'))).toBeNull();
  expect(viewAt(cards, '/outside/shots/a.png')).toBeNull();
  expect(viewAt(cards, 'a.png')).toBeNull();
  const image = images[0]!;
  if (image.type !== 'artifact') throw new Error('missing snapshot');
  expect(image).toMatchObject({ width: 1, height: 1 });
  expect(image.preview).toBeUndefined();
  const messageId = messages.find(m => m.parts.includes(image))!.id;
  await waitFor(() => mediaPreviews(harness.core.journal.db, messageId).has(0));
  const compact = await client.call('threads.get', { threadId, compactImages: true });
  expect(compact.messages.find(m => m.id === messageId)?.parts[0]).toMatchObject({ preview: expect.stringMatching(/^data:image\/png;base64,/) });
  const preview = await client.call('artifacts.read', { threadId, messageId, artifactId: image.id, previewMax: 704, ticket: false });
  expect(preview.url).toStartWith('data:image/');
  const content = await client.call('artifacts.read', { threadId, messageId, artifactId: image.id });
  const response = await fetch(new URL(content.url, harness.url.replace(/^ws/, 'http')));
  expect(Buffer.from(await response.arrayBuffer())).toEqual(png);
});

test('a gallery finishes while placeholder decoding is suspended and only compact pages acquire blurs', async () => {
  const gate = Promise.withResolvers<void>();
  const original = Bun.Image.prototype.placeholder;
  const decode = spyOn(Bun.Image.prototype, 'placeholder').mockImplementation(async function (this: Bun.Image) {
    await gate.promise;
    return original.call(this);
  });
  const names = ['one.png', 'two.png', 'three.png', 'four.png'];
  for (const name of names) writeFileSync(join(harness.dataDir, name), png);
  try {
    const prompt = names.map(name => `![Photo](${name})`).join('\n\n');
    const turn = await client.call('turns.start', { threadId, prompt });
    await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done', 2000);
    expect(decode).toHaveBeenCalledTimes(3);
    const page = () => client.call('threads.get', { threadId, compactImages: true, sync: true });
    const first = await page();
    const images = first.messages.filter(m => m.parts[0]?.type === 'artifact');
    expect(images).toHaveLength(names.length);
    for (const message of images) expect(message.parts[0]).toMatchObject({ width: 1, height: 1 });
    gate.resolve();
    await waitFor(() => images.every(m => mediaPreviews(harness.core.journal.db, m.id).get(0)));
    const second = await page();
    expect(first.messagesSync).toBeDefined();
    expect(second.messagesSync).toEqual(first.messagesSync);
    for (const { id } of images) {
      expect(second.messages.find(m => m.id === id)?.parts[0]).toHaveProperty('preview');
      expect(harness.core.journal.getMessage(id)?.parts[0]).not.toHaveProperty('preview');
    }
    const protectedImage = images[0]!;
    harness.core.journal.setSetting(`shared-publication:${protectedImage.id}`, { threadId, files: [] });
    const permit = spyOn(harness.core.sharedAccess, 'publication');
    try {
      harness.core.bus.emit('message.started', harness.core.journal.getMessage(protectedImage.id)!);
      const denied = await page();
      expect(denied.messages.find(m => m.id === protectedImage.id)?.parts[0]).not.toHaveProperty('preview');
      expect(denied.messages.find(m => m.id === images[1]!.id)?.parts[0]).toHaveProperty('preview');
      expect(permit).not.toHaveBeenCalled();
      const part = protectedImage.parts[0];
      if (part?.type !== 'artifact') throw new Error('missing snapshot');
      const read = client.call('artifacts.read', { threadId, messageId: protectedImage.id, artifactId: part.id, previewMax: 704 });
      expect(await thrown(read)).toThrow('no captured source authority');
      expect(permit).toHaveBeenCalledTimes(1);
      const scope = spyOn(harness.core.sharedAccess, 'bound');
      try {
        const lookup = harness.core.media.lookup(threadId);
        for (const { id, parts } of images) {
          const image = parts[0];
          if (image?.type !== 'artifact') throw new Error('missing snapshot');
          expect(lookup(id, 0, image) !== null).toBe(id !== protectedImage.id);
        }
        expect(scope).toHaveBeenCalledTimes(1);
        // A later projection must see a new history restriction, including on an already cached blur.
        harness.core.journal.setSetting(`shared-file-letters:${threadId}`, { bindings: [], legacy: true, peers: [] });
        const other = images[1]!;
        const image = other.parts[0];
        if (image?.type !== 'artifact') throw new Error('missing snapshot');
        expect(harness.core.media.lookup(threadId)(other.id, 0, image)).toBeNull();
      } finally { scope.mockRestore(); }
    } finally { permit.mockRestore(); }
  } finally { gate.resolve(); decode.mockRestore(); }
});

test('image examples, remote URLs, bad files and paths outside the folder stay links', async () => {
  const root = harness.dataDir;
  writeFileSync(join(root, 'real.png'), png);
  writeFileSync(join(root, 'empty.png'), '');
  writeFileSync(join(root, 'fake.png'), 'text instead of image bytes');
  const outside = root + '.png';
  writeFileSync(outside, png);
  try {
    if (process.platform !== 'win32') symlinkSync(outside, join(root, 'link.png'));
    const prompt = [
      '~~~md', '![](real.png)', '~~~', '```', '![](real.png)', '```',
      '', '  ## The character `', 'Example `', '![](real.png)', '` to copy.', '',
      '## The character `', 'Example `', '![](real.png)', '` to copy.', 'Use `` with `', '![](real.png)', '`` here.',
      'inline ![](real.png)', '    ![](real.png)', '![](https://example.test/real.png)',
      '![](missing.png)', '![](empty.png)', '![](fake.png)', '![](link.png)', `![](<${outside}>)`,
    ].join('\n');
    const turn = await client.call('turns.start', { threadId, prompt });
    await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
    expect([...harness.core.journal.walkTurnMessages(threadId, turn.id)]
      .flatMap(m => m.parts).filter(p => p.type === 'artifact' || p.type === 'file')).toEqual([]);
  } finally { rmSync(outside); }
});

test.each([
  ['a list fence', '- ```md\n  ![](hidden.png)\n  ```'],
  ['a fence after display math', '$$\na\n~~~+b\n$$\n~~~\n![](hidden.png)\n~~~'],
])('%s protects the example and closes before the next image', async (_, example) => {
  for (const name of ['hidden.png', 'result.png']) writeFileSync(join(harness.dataDir, name), png);
  const prompt = 'Gallery\n' + example + '\n\n![](result.png)';
  const turn = await client.call('turns.start', { threadId, prompt });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  const images = [...harness.core.journal.walkTurnMessages(threadId, turn.id)]
    .flatMap(m => m.parts).filter(p => p.type === 'artifact');
  expect(images.map(p => p.source)).toEqual(['result.png']);
});

test('a gallery keeps distinct files, the final answer and any explicit attachment', async () => {
  const paths = ['pic.png', ...Array.from({ length: 9 }, (_, i) => `v${i + 1}/pic.png`)];
  for (const [index, path] of paths.entries()) {
    mkdirSync(join(harness.dataDir, `v${index}`));
    writeFileSync(join(harness.dataDir, path), png);
  }
  mkdirSync(join(harness.dataDir, 'branch'));
  writeFileSync(join(harness.dataDir, 'branch/fresh.png'), png);
  writeFileSync(join(harness.dataDir, 'fresh.png'), png);
  const misses = Array.from({ length: 23 }, (_, i) => `missing${i}.png`);
  const prompt = '[permission]\nGallery\n\n' + ['fresh.png', ...misses, ...paths].map(path => `![](${path})`).join('\n\n');
  await client.call('threads.subscribe', { threadId });
  const requested = client.next('permission.requested');
  const turn = await client.call('turns.start', { threadId, prompt });
  const permission = await requested;
  await agent.call('artifacts.publish', { threadId, path: 'branch/fresh.png' });
  await agent.call('artifacts.publish', { threadId, path: paths[0]! });
  await client.call('permissions.answer', { requestId: permission.id, decision: 'allow' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  const files = [...harness.core.journal.walkTurnMessages(threadId, turn.id)]
    .flatMap(m => m.parts).filter(p => p.type === 'artifact' || p.type === 'file');
  expect(files.map(p => p.source)).toEqual(['branch/fresh.png', ...paths]);
  expect(turnResult(harness.core, harness.core.journal.getTurn(turn.id))).toContain('Gallery');
});

test('automatic image limits count oversized attempts and cap the gallery', async () => {
  const fd = openSync(join(harness.dataDir, 'large.png'), 'w');
  try { ftruncateSync(fd, 65 * 1024 * 1024); } finally { closeSync(fd); }
  const paths = Array.from({ length: 18 }, (_, i) => `${i}.png`);
  for (const path of paths) writeFileSync(join(harness.dataDir, path), png);
  const missing = Array.from({ length: 15 }, (_, i) => `missing${i}.png`);
  const prompt = ['Cards', ...['large.png', ...missing, ...paths].map(path => `![](${path})`)].join('\n');
  const turn = await client.call('turns.start', { threadId, prompt });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  const images = [...harness.core.journal.walkTurnMessages(threadId, turn.id)]
    .flatMap(m => m.parts).filter(p => p.type === 'artifact');
  expect(images.map(p => p.source)).toEqual(paths.slice(0, 16));
}, 15000);

test('a failed image reply leaves no automatic copy', async () => {
  writeFileSync(join(harness.dataDir, 'pic.png'), png);
  const turn = await client.call('turns.start', { threadId, prompt: 'Example\n![](pic.png)\n[error]' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'error');
  expect([...harness.core.journal.walkTurnMessages(threadId, turn.id)]
    .flatMap(m => m.parts).some(p => p.type === 'artifact')).toBe(false);
});

test('incognito answers leave no automatic image in the persistent store', async () => {
  const { accountId } = harness.core.threads.require(threadId);
  const thread = await client.call('threads.create', {
    projectId: harness.core.projects.drafts().id, accountId, providerId: 'echo', incognito: true,
  });
  const dir = join(harness.dataDir, 'artifacts');
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(thread.cwd, 'private.png'), png);
  const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'Private\n![](private.png)' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  expect(readdirSync(dir)).toEqual([]);
});

test('AVIF accepts compatible brands only inside the declared file type box', async () => {
  const header = Buffer.from('00000018667479706d696631000000006d69663161766966', 'hex');
  writeFileSync(join(harness.dataDir, 'valid.avif'), header);
  header.writeUInt32BE(20);
  writeFileSync(join(harness.dataDir, 'other.avif'), header);
  const turn = await client.call('turns.start', { threadId, prompt: 'Files\n![](other.avif)\n![](valid.avif)' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  const images = [...harness.core.journal.walkTurnMessages(threadId, turn.id)]
    .flatMap(m => m.parts).filter(p => p.type === 'artifact');
  expect(images.map(p => p.source)).toEqual(['valid.avif']);
});

test('a BMP header needs a plausible size and pixel offset, not just the two signature bytes', async () => {
  const bmp = Buffer.from('424d3a0000000000000036000000280000000100000001000000010018000000000004000000000000000000000000000000000000000000ff00', 'hex');
  writeFileSync(join(harness.dataDir, 'valid.bmp'), bmp);
  writeFileSync(join(harness.dataDir, 'report.bmp'), 'BMW maintenance report');
  const turn = await client.call('turns.start', { threadId, prompt: 'Files\n![](report.bmp)\n![](valid.bmp)' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  const images = [...harness.core.journal.walkTurnMessages(threadId, turn.id)]
    .flatMap(m => m.parts).filter(p => p.type === 'artifact');
  expect(images.map(p => p.source)).toEqual(['valid.bmp']);
});

test.skipIf(process.platform === 'win32')('a timestamp in a local image name can contain a colon', async () => {
  writeFileSync(join(harness.dataDir, '12:30.png'), png);
  const turn = await client.call('turns.start', { threadId, prompt: 'Shot\n![](12:30.png)' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  const parts = [...harness.core.journal.walkTurnMessages(threadId, turn.id)].flatMap(m => m.parts);
  expect(parts.some(p => p.type === 'artifact' && p.source === '12:30.png')).toBe(true);
});

test('a change of folder during the first copy cannot publish the next image from the new folder', async () => {
  const { core, dataDir } = harness;
  const cwd = join(dataDir, 'moved');
  mkdirSync(cwd);
  writeFileSync(join(dataDir, 'first.png'), png);
  writeFileSync(join(cwd, 'second.png'), png);
  const file = core.sharedAccess.file.bind(core.sharedAccess);
  const move = spyOn(core.sharedAccess, 'file').mockImplementation((id, path, action, ...args) => {
    const permit = file(id, path, action, ...args);
    if (action === 'publish') core.journal.putThread({ ...core.threads.require(id), cwd });
    return permit;
  });
  try {
    const turn = await client.call('turns.start', { threadId, prompt: 'Gallery\n![](first.png)\n![](second.png)' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done');
    await waitFor(() => readdirSync(join(dataDir, 'artifacts')).length === 0);
  } finally { move.mockRestore(); }
});

test.each(['first.png', 'pic.png'])('Stop during the copy of %s discards the whole gallery', async stopped => {
  const { core, dataDir } = harness;
  writeFileSync(join(dataDir, 'first.png'), png);
  writeFileSync(join(dataDir, 'pic.png'), png);
  const file = core.sharedAccess.file.bind(core.sharedAccess);
  const stop = spyOn(core.sharedAccess, 'file').mockImplementation((id, path, action, ...args) => {
    const permit = file(id, path, action, ...args);
    if (action === 'publish' && path === stopped) core.journal.requestStop(core.journal.runningTurn(id)!.id);
    return permit;
  });
  try {
    const turn = await client.call('turns.start', { threadId, prompt: 'Example\n![](first.png)\n![](pic.png)' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'stopped');
    expect([...core.journal.walkTurnMessages(threadId, turn.id)]
      .flatMap(m => m.parts).some(p => p.type === 'artifact')).toBe(false);
    await waitFor(() => readdirSync(join(dataDir, 'artifacts')).length === 0);
  } finally { stop.mockRestore(); }
});

test('a failed gallery write leaves no partial messages or files and the turn still finishes', async () => {
  const { core, dataDir } = harness;
  for (const name of ['first.png', 'last.png']) writeFileSync(join(dataDir, name), png);
  const put = core.journal.putMessage.bind(core.journal);
  let writes = 0;
  const write = spyOn(core.journal, 'putMessage').mockImplementation(message => {
    if (message.parts[0]?.type === 'artifact' && ++writes === 2) throw new Error('injected gallery failure');
    return put(message);
  });
  const published: string[] = [];
  core.bus.onCommitted((name, event) => {
    if (name === 'message.started' && (event as Message).parts[0]?.type === 'artifact') published.push((event as Message).id);
  });
  try {
    const turn = await client.call('turns.start', { threadId, prompt: 'Gallery\n![](first.png)\n![](last.png)' });
    await waitFor(() => core.journal.getTurn(turn.id)?.status === 'done');
    expect(writes).toBe(2);
    expect(published).toEqual([]);
    expect([...core.journal.walkTurnMessages(threadId, turn.id)]
      .flatMap(m => m.parts).some(p => p.type === 'artifact')).toBe(false);
    await waitFor(() => readdirSync(join(dataDir, 'artifacts')).length === 0);
  } finally { write.mockRestore(); }
});

test('snapshot tickets evict old reports under the shared budget and expire even after being read', () => {
  const tickets = new FileTickets();
  const now = Date.now();
  const data = new Uint8Array(ARTIFACT_MAX_BYTES / 16);
  const file = { data, name: 'report.txt', mime: 'text/plain' };
  const ordinary = tickets.mintBytes('ordinary', () => file, now);
  try {
    // Reuse the backing buffer to exercise the cumulative limit without allocating it in the test.
    const snapshots = Array.from({ length: 17 }, () => tickets.mintSnapshot(file, now));
    expect(tickets.bytes(snapshots[0]!, now)).toBeNull();
    expect(tickets.bytes(snapshots[1]!, now)?.data).toBe(data);
    const last = snapshots[16]!;
    expect(tickets.bytes(last, now + FILE_TICKET_TTL_MS - 1)?.noStore).toBe(true);
    expect(tickets.bytes(ordinary, now + FILE_TICKET_TTL_MS - 1)).toBe(file);
    expect(tickets.bytes(last, now + FILE_TICKET_TTL_MS)).toBeNull();
    expect(tickets.bytes(ordinary, now + FILE_TICKET_TTL_MS)).toBe(file);
  } finally { tickets.forgetAll(); }
});

test('agent CLI publishes immutable PDF bytes and subscribed clients receive the card', async () => {
  await client.call('threads.subscribe', { threadId });
  const path = join(harness.dataDir, 'report with spaces.pdf');
  const data = Buffer.from('%PDF-1.4\nreport\0bytes');
  writeFileSync(path, data);
  let output = '', error = '';
  const code = await runCli(['attach', path, '--json'], {
    cwd: harness.dataDir, env: { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId) },
    out: text => output += text, err: text => error += text,
  });
  expect(error).toBe(''); expect(code).toBe(0);
  const sent = JSON.parse(output);
  expect(sent.role).toBe('assistant');
  // `source` is what a line of the answer names to draw the file there; the plain output prints that line.
  expect(sent.parts[0]).toEqual({ type: 'file', name: 'report with spaces.pdf', mimeType: 'application/pdf', data: data.toString('base64'), source: 'report with spaces.pdf' });
  output = '';
  expect(await runCli(['attach', path], {
    cwd: harness.dataDir, env: { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId) },
    out: text => output += text, err: text => error += text,
  })).toBe(0);
  expect(output).toContain('place: ![](<report with spaces.pdf>) alone on a line of your answer, right after the paragraph it explains');
  rmSync(path);
  const history = await client.call('threads.get', { threadId });
  expect(history.messages.find(m => m.id === sent.id)?.parts).toEqual(sent.parts);
});

test('agent CLI publishes a real command result and its capture with the verification limits', async () => {
  const turn = await client.call('turns.start', { threadId, prompt: '[tool-stream] Review ready' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  const finished = harness.core.journal.getTurn(turn.id);
  const answer = turnResult(harness.core, finished);
  expect(answer).toContain('Review ready');
  const call = [...harness.core.journal.walkTurnMessages(threadId, turn.id)].find(message => message.parts.some(part => part.type === 'tool'))!;
  const tool = call.parts.find(part => part.type === 'tool')!;
  expect(tool.output).toBeTruthy();
  const line = tool.output!.trim().split(/\r?\n/)[0]!;
  const marker = 'PROOF_TEST_VALUE_3429bc';
  harness.core.secrets.masks.add('thread:another-thread', 'test', 'PROOF_VALUE', new TextEncoder().encode(marker));
  const published = new Map<string, Message>();
  await client.call('threads.subscribe', { threadId });
  client.on('message.started', message => published.set(message.id, message));
  writeFileSync(join(harness.dataDir, 'desktop.png'), 'capture bytes');
  async function proof(result: string) {
    let out = '', err = '';
    const code = await runCli(['proof', call.id, result, `Windows reste à vérifier. ${marker}`, 'desktop.png', '--json'], {
      cwd: harness.dataDir, env: { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId) },
      out: text => out += text, err: text => err += text,
    });
    return { code, out, err };
  }
  expect(await proof('made up result')).toMatchObject({ code: expect.any(Number), err: expect.stringContaining('expected a line from exactly one completed command') });
  const sent = await proof(line);
  expect([sent.code, sent.err]).toEqual([0, '']);
  const message = JSON.parse(sent.out);
  expect(message.parts).toEqual([
    { type: 'text', text: expect.stringContaining(`${line}\n`), proof: true, proofSource: { messageId: call.id, toolId: tool.toolId, status: 'done' } },
    expect.objectContaining({ type: 'file', name: 'desktop.png' }),
  ]);
  expect(message.parts[0].text).toContain(`Windows reste à vérifier. ${secretMask('PROOF_VALUE')}`);
  expect(message.parts[0].text).not.toContain(marker);
  expect(harness.core.journal.getMessage(message.id)).toMatchObject({ turnId: turn.id, parts: message.parts });
  await waitFor(() => published.has(message.id));
  expect(published.get(message.id)?.parts).toEqual(message.parts);
  expect(turnResult(harness.core, finished)).toBe(answer);
  const fork = await client.call('threads.fork', { threadId, messageId: message.id });
  const copied = (await client.call('threads.get', { threadId: fork.id })).messages.at(-1)?.parts[0];
  if (copied?.type !== 'text' || !copied.proofSource) throw new Error('Missing copied proof');
  const { messageId, toolId } = copied.proofSource;
  expect(messageId).not.toBe(call.id);
  expect((await client.call('messages.toolOutput', { threadId: fork.id, messageId, toolId })).output).toBe(tool.output);
});

test('refuses unrelated threads, outside paths, missing files, directories and oversized data', async () => {
  const other = await echoThread(harness, client, 'another thread');
  expect(await thrown(agent.call('artifacts.publish', { threadId: other.threadId, path: 'report.pdf' }))).toThrow('is for thread');
  for (const [path, reason] of [['../outside.pdf', 'leaves'], ['missing.pdf', 'does not exist'], ['.', 'not a file']]) {
    expect(await thrown(agent.call('artifacts.publish', { threadId, path: path! }))).toThrow(reason!);
  }
  const fd = openSync(join(harness.dataDir, 'huge.bin'), 'w');
  try { ftruncateSync(fd, ARTIFACT_MAX_BYTES + 1); } finally { closeSync(fd); }
  expect(await thrown(agent.call('artifacts.publish', { threadId, path: 'huge.bin' }))).toThrow('512 MB');
});

test('publishes an empty file and refuses a thread without a turn or an archived thread', async () => {
  writeFileSync(join(harness.dataDir, 'empty.txt'), '');
  const sent = await agent.call('artifacts.publish', { threadId, path: 'empty.txt' });
  expect(sent.parts[0]).toMatchObject({ type: 'file', data: '' });
  const fresh = await echoThread(harness, client, 'fresh');
  expect(await thrown(client.call('artifacts.publish', { threadId: fresh.threadId, path: 'empty.txt' }))).toThrow('with a turn');
  await client.call('threads.archive', { threadId, archived: true });
  expect(await thrown(client.call('artifacts.publish', { threadId, path: 'empty.txt' }))).toThrow('active thread');
});

test('PDF links are binary tickets even when the document contains no NUL bytes', async () => {
  writeFileSync(join(harness.dataDir, 'ascii.pdf'), '%PDF-1.4\n%%EOF');
  const file = await client.call('files.read', { threadId, path: 'ascii.pdf' });
  expect(file).toMatchObject({ kind: 'binary', mime: 'application/pdf' });
});

test('a PDF of the folder comes with its bytes for the panel preview, a file only named .pdf does not', async () => {
  writeFileSync(join(harness.dataDir, 'report.pdf'), '%PDF-1.4\n%%EOF');
  writeFileSync(join(harness.dataDir, 'fake.pdf'), '<html>not a pdf</html>');
  const real = await client.call('files.read', { threadId, path: 'report.pdf' });
  expect(real).toMatchObject({ kind: 'binary', mime: 'application/pdf', data: Buffer.from('%PDF-1.4\n%%EOF').toString('base64') });
  const fake = await client.call('files.read', { threadId, path: 'fake.pdf' });
  expect(fake).toMatchObject({ kind: 'binary', mime: 'application/pdf' });
  expect('data' in fake).toBe(false);
});

test('large snapshots stay out of JSON, seek over HTTP, renew, survive restart and remain scoped', async () => {
  const original = join(harness.dataDir, 'long video.mp4');
  const bytes = Buffer.alloc(24 * 1024 * 1024, 73);
  bytes.write('beginning'); bytes.write('end', bytes.length - 3);
  writeFileSync(original, bytes);
  const sent = await agent.call('artifacts.publish', { threadId, path: original });
  expect(JSON.stringify(sent).length).toBeLessThan(1024);
  const part = sent.parts[0];
  expect(part).toMatchObject({ type: 'artifact', bytes: bytes.length, name: 'long video.mp4', mimeType: 'video/mp4', source: 'long video.mp4' });
  if (part?.type !== 'artifact') throw new Error('missing snapshot');
  rmSync(original);
  const params = { threadId, messageId: sent.id, artifactId: part.id };
  const content = await client.call('artifacts.read', params);
  const url = new URL(content.url, harness.url.replace(/^ws/, 'http'));
  const response = await fetch(url, { headers: { range: 'bytes=0-8' } });
  expect(response.status).toBe(206);
  expect(response.headers.get('content-range')).toBe(`bytes 0-8/${bytes.length}`);
  expect(response.headers.get('content-disposition')).toContain('long%20video.mp4');
  expect(await response.text()).toBe('beginning');
  const tail = await fetch(url, { headers: { range: 'bytes=-3' } });
  expect(await tail.text()).toBe('end');
  expect((await fetch(url, { headers: { range: `bytes=${bytes.length}-` } })).status).toBe(416);
  const renewed = await client.call('artifacts.read', { ...params, renew: content.url.split('/').at(-1)! });
  expect(renewed.url).toBe(content.url);
  expect(harness.core.fileTickets.resolve(content.url.split('/').at(-1)!, Date.now() + FILE_TICKET_TTL_MS + 1)).toBeNull();
  expect((await fetch(url)).status).toBe(404);
  const other = await echoThread(harness, client, 'other');
  expect(await thrown(agent.call('artifacts.read', { ...params, threadId: other.threadId }))).toThrow('is for thread');
  expect(await thrown(client.call('artifacts.read', { ...params, threadId: other.threadId }))).toThrow('from this message and thread');
  expect(await thrown(client.call('artifacts.read', { ...params, artifactId: '../journal.db' }))).toThrow('from this message and thread');
  const { grant } = await client.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'phone', version: 'test' } });
  try {
    const downloaded = await phone.call('artifacts.read', params);
    expect(Buffer.from(await (await fetch(new URL(downloaded.url, url))).arrayBuffer())).toEqual(bytes);
    expect(await thrown(phone.call('files.read', { threadId, path: 'journal.db' }))).toThrow('data folder');
  } finally { phone.close(); }
  // Reopen the persisted journal with a fresh ticket store, as a new core does.
  const reopened = new Journal(join(harness.dataDir, 'journal.db'));
  try {
    const tickets = new FileTickets();
    const restored = await readArtifact({ threads: harness.core.threads, journal: reopened, dataDir: harness.dataDir, fileTickets: tickets, sharedAccess: harness.core.sharedAccess } as typeof harness.core, params);
    expect(restored.bytes).toBe(bytes.length);
    expect(tickets.resolve(restored.url.split('/').at(-1)!)).not.toBeNull();
    expect(reopened.getMessage(sent.id)?.parts).toEqual(sent.parts);
  } finally { reopened.close(); }
  expect(readdirSync(join(harness.dataDir, 'artifacts'))).toEqual([part.id]);
  const abandoned = join(harness.dataDir, 'artifacts', 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa.partial');
  writeFileSync(abandoned, 'incomplete');
  utimesSync(abandoned, 1, 1);
  // A view's gzipped copy goes with its snapshot; one whose snapshot nobody references goes too.
  writeFileSync(join(harness.dataDir, 'artifacts', `${part.id}.gz`), 'copy');
  writeFileSync(join(harness.dataDir, 'artifacts', 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb.gz'), 'orphan');
  // Retention keeps a snapshot still referenced by a fork, even after its original message is gone.
  const clone = { ...sent, id: 'msg_fork_fixture', threadId: other.threadId };
  harness.core.journal.putMessage(clone);
  harness.core.journal.db.query('DELETE FROM messages WHERE id = ?').run(sent.id);
  await pruneArtifactSnapshots(harness.core, Date.now() + 2 * 86_400_000);
  expect(readdirSync(join(harness.dataDir, 'artifacts')).sort()).toEqual([part.id, `${part.id}.gz`]);
  // The scan reads only the rows that hold an artifact, through their index: every message of a large journal took seconds.
  const plan = (harness.core.journal.db.query(`EXPLAIN QUERY PLAN ${ARTIFACT_REFERENCES}`).all() as { detail: string }[]).map(row => row.detail);
  expect(plan).toContain('SCAN messages USING INDEX messages_artifacts');
  harness.core.journal.db.query('DELETE FROM messages WHERE id = ?').run(clone.id);
  await pruneArtifactSnapshots(harness.core, Date.now() + 2 * 86_400_000);
  expect(readdirSync(join(harness.dataDir, 'artifacts'))).toEqual([]);
});

test('a journal write during the reference scan leads to a rescan, not to a pass that deletes nothing', async () => {
  // A journal of its own: the test core's writes after its turn would interrupt the scans too.
  const dataDir = join(harness.dataDir, 'retention');
  const directory = join(dataDir, 'artifacts');
  mkdirSync(directory, { recursive: true });
  const journal = new Journal(join(dataDir, 'journal.db'));
  const core = { dataDir, journal } as unknown as typeof harness.core;
  const orphan = join(directory, 'cccccccc-cccc-cccc-cccc-cccccccccccc');
  writeFileSync(orphan, 'nobody references this');
  journal.db.run('CREATE TABLE scratch (n INTEGER)');
  const query = journal.db.query.bind(journal.db);
  // Every check of the write counter after a scan sees a turn persisting its stream first. Only the
  // retention pass's reads count: the WAL checkpointer reads the counter too, on its own timer.
  let busy = 0, checks = 0;
  journal.db.query = ((sql: string) => {
    if (sql === 'SELECT total_changes() AS count' && (checks += 1) % 2 === 0 && busy > 0) {
      busy -= 1;
      query('INSERT INTO scratch (n) VALUES (1)').run();
    }
    return query(sql);
  }) as typeof journal.db.query;
  const later = Date.now() + 2 * 86_400_000;
  try {
    // Written over during the first scan only: the rescan deletes it in the same pass.
    busy = 1;
    const done = await pruneArtifactSnapshots(core, later);
    expect(readdirSync(directory)).not.toContain('cccccccc-cccc-cccc-cccc-cccccccccccc');
    expect(done).toBe(true);
    // Written over during both scans: nothing goes, and the pass says it left work for a retry.
    writeFileSync(orphan, 'nobody references this');
    busy = 2; checks = 0;
    expect(await pruneArtifactSnapshots(core, later)).toBe(false);
    expect(readdirSync(directory)).toContain('cccccccc-cccc-cccc-cccc-cccccccccccc');
  } finally { journal.db.query = query; journal.close(); }
});

test('a transient snapshot read failure leaves the blur eligible for the next page', async () => {
  const { snapshotWindowCapture } = await import('../src/artifacts.ts');
  const { part, discard } = await snapshotWindowCapture(harness.core, 'window.png', png);
  const message: Message = { id: 'msg_retry', threadId, turnId: 'trn_capture', role: 'assistant', state: 'complete',
    createdAt: Date.now(), parts: [part] };
  const decode = spyOn(Bun.Image.prototype, 'placeholder').mockRejectedValueOnce(Object.assign(new Error('read failed'), { code: 'EIO' }));
  try {
    harness.core.journal.putMessage(message);
    const page = () => client.call('threads.get', { threadId, compactImages: true });
    await page();
    await waitFor(() => decode.mock.calls.length === 1);
    await client.call('settings.get', {});
    expect(mediaPreviews(harness.core.journal.db, message.id).has(0)).toBe(false);
    await page();
    await waitFor(() => !!mediaPreviews(harness.core.journal.db, message.id).get(0));
    expect(decode).toHaveBeenCalledTimes(2);
  } finally { decode.mockRestore(); await discard(); }
});

test('a window capture carries dimensions and warms its blur only once committed', async () => {
  const { snapshotWindowCapture } = await import('../src/artifacts.ts');
  const { noisyPng } = await import('./fixtures/noisy-png.ts');
  const bytes = Buffer.from(noisyPng(64, 48), 'base64');
  const { part, discard } = await snapshotWindowCapture(harness.core, 'window.png', bytes);
  try {
    expect(part.width).toBe(64);
    expect(part.height).toBe(48);
    expect(part.preview).toBeUndefined();
    const message: Message = { id: 'msg_captured', threadId, turnId: 'trn_capture', role: 'assistant', state: 'complete',
      createdAt: Date.now(), parts: [{ type: 'text', text: 'Capture' }, part] };
    harness.core.journal.putMessage(message);
    harness.core.bus.emit('message.started', message);
    await waitFor(() => mediaPreviews(harness.core.journal.db, message.id).has(1));
    expect(mediaPreviews(harness.core.journal.db, message.id).get(1)).toStartWith('data:image/png;base64,');
  } finally {
    await discard();
  }
});
