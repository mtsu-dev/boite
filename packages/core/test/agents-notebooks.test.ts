import { afterEach, expect, test } from 'bun:test';
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_MEMORY_MAX, AGENT_NOTEBOOK_MAX, AGENT_NOTEBOOKS_MAX } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { botCommand } from '../src/agents/cli.ts';
import { agentContext } from '../src/agents/context.ts';
import { MEMORY_TARGET } from '../src/agents/pass-child.ts';
import { mergeBlocks } from '../src/agents/memory-notebooks.ts';
import { makeAgent, scripted, settled } from './agent-fixture.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

const PASS = 'You keep the long-term memory of';
const BLOCK = 'Boite: who you are, as a mochi.';
const LONG = 'Boite: this conversation was compacted';

/** A core, its owner's client, and `ask`: one turn of a thread, its prompt as the driver `d` saw it. */
async function core(d: ReturnType<typeof driver>) {
  const h = await startTestCore(); cores.push(h);
  const client = await h.connect();
  const ask = async (threadId: string, prompt: string): Promise<string> => {
    const count = d.prompts.get(threadId)?.length ?? 0;
    await client.call('turns.start', { threadId, prompt });
    await waitFor(() => (d.prompts.get(threadId)?.length ?? 0) === count + 1 && settled(h, threadId));
    return d.prompts.get(threadId)!.at(-1)!;
  };
  return { h, client, ask };
}

/** Each turn's prompt, per thread; `reply` answers it, the memory pass included. */
function driver(reply: (prompt: string, threadId: string) => { text: string; hold?: boolean; compacted?: boolean } = () => ({ text: 'Noted.' })) {
  const d = scripted(ctx => reply(ctx.prompt, ctx.thread.id));
  restores.push(d.restore);
  return d;
}

test('remember --domain starts a notebook and files under its section, memory --domain reads it, and the block lists it once there is one', async () => {
  const d = driver();
  const { h, client, ask } = await core(d);
  const { agent, threadId } = await makeAgent(h, client);
  const brain = h.core.workforce.resident.brain(agent.id);
  const memory = brain.memory;
  // A brain without notebooks: no section, the block as before.
  expect(agentContext(h.core, agent).text).not.toContain('Your notebooks');
  expect(await botCommand(client, threadId, ['memory'])).toEqual({ memory: `${brain.path}/MEMORY.md`, text: memory });

  const started = await botCommand(client, threadId, ['remember', '--domain', 'Release Train', '--about', 'freeze dates and owners', 'Freeze on Monday']) as Record<string, unknown>;
  expect(started).toMatchObject({ noted: 'Freeze on Monday', notebook: join(brain.path, 'notebooks', 'release-train.md'), created: true });
  const file = () => readFileSync(join(brain.path, 'notebooks', 'release-train.md'), 'utf8');
  expect(file()).toMatch(/^# release-train: freeze dates and owners\n\n- \d{4}-\d{2}-\d{2} Freeze on Monday\n$/);
  // A section it lacks is added with the line under it; the next note under it goes there, not at the end.
  await botCommand(client, threadId, ['remember', '--domain', 'release-train', '--section', 'Owners', 'Lin signs']);
  await botCommand(client, threadId, ['remember', '--domain', 'release-train', '--section', 'Dates', 'Freeze moved to Tuesday']);
  await botCommand(client, threadId, ['remember', '--domain', 'release-train', '--section', 'Owners', 'Sam backs up']);
  expect(file()).toMatch(/^# release-train: freeze dates and owners\n\n- \S+ Freeze on Monday\n\n## Owners\n- \S+ Lin signs\n- \S+ Sam backs up\n\n## Dates\n- \S+ Freeze moved to Tuesday\n$/);
  await botCommand(client, threadId, ['remember', '--domain', 'release-train', '--replace', 'Sam', 'Sam is away']);
  expect(file()).toContain('Sam is away\n');
  expect(file()).not.toContain('Sam backs up');

  expect(await botCommand(client, threadId, ['memory', '--domain', 'Release-Train'])).toEqual({ notebook: join(brain.path, 'notebooks', 'release-train.md'), characters: file().length, text: file() });
  expect(await botCommand(client, threadId, ['memory'])).toEqual({ memory: `${brain.path}/MEMORY.md`, text: memory, notebooks: [`release-train, ${file().length} characters: freeze dates and owners`] });
  expect(await thrown(botCommand(client, threadId, ['memory', '--domain', 'garden']))).toThrow('no notebook garden in');
  // A flag named after an Object property is no flag of these commands.
  expect(await thrown(botCommand(client, threadId, ['memory', '--constructor', 'x']))).toThrow('mochi memory takes only --domain <name>');
  // MEMORY.md is not touched, and the next turn hears the list as a section of its block.
  expect(h.core.workforce.resident.brain(agent.id).memory).toBe(memory);
  const next = await ask(threadId, 'Next');
  expect(next).toContain(`Notebooks:\nYour notebooks, in ${join(brain.path, 'notebooks')}, each read only when its subject comes up (boite mochi memory --domain <name>):\n- release-train, under 1k characters: freeze dates and owners`);
  expect(next).not.toContain('Freeze on Monday');
  // A fresh session hears it whole in the block.
  await client.call('agents.session.new', { agentId: agent.id });
  const fresh = await ask(threadId, 'Fresh');
  expect(fresh).toContain(BLOCK);
  expect(fresh).toContain('- release-train, under 1k characters: freeze dates and owners');
}, 30_000);

test('a notebook name is letters, digits, - or _; notebooks are capped in size and count; a linked folder is refused; a full MEMORY.md points to the notebooks', async () => {
  const { h, client } = await core(driver());
  const { agent, threadId } = await makeAgent(h, client);
  const brain = h.core.workforce.resident.brain(agent.id);
  const folder = join(brain.path, 'notebooks');
  const own = await connect(h.url, h.core.agents.tokenFor(threadId));
  try {
    const note = (name: string, text = 'A fact') => own.call('agents.notebook.note', { threadId, name, text });
    for (const name of ['../MEMORY', 'a/b', 'C:x', '.hidden', 'x.md', 'notes\\x']) expect(await thrown(note(name))).toThrow('domain: expected a notebook name');
    expect(await thrown(note('CON'))).toThrow('a name Windows reserves');
    expect(existsSync(folder)).toBe(false);

    mkdirSync(folder);
    writeFileSync(join(folder, 'big.md'), `# big\n${'x'.repeat(AGENT_NOTEBOOK_MAX - 20)}\n`);
    expect(await thrown(note('big', 'One more line that does not fit'))).toThrow(`notebooks/big.md would hold`);
    // Another mochi's MEMORY.md copied in as a notebook is listed as it is.
    writeFileSync(join(folder, 'imported.md'), '# Memory\n- the old mochi knew this\n');
    writeFileSync(join(folder, 'Upper.md'), 'not listed: its name is not one Boite writes\n');
    mkdirSync(join(folder, 'folder.md'));
    expect((await own.call('agents.notebooks.list', { threadId })).notebooks.map(n => n.name)).toEqual(['big', 'imported']);

    for (let i = 0; i < AGENT_NOTEBOOKS_MAX - 2; i += 1) writeFileSync(join(folder, `n${i}.md`), `# n${i}\n`);
    expect(await thrown(note('one-too-many'))).toThrow(`holds ${AGENT_NOTEBOOKS_MAX} notebooks, the most a mochi keeps`);
    expect((await note('imported', 'Still noted')).created).toBe(false);

    // MEMORY.md full: the refusal says where the fact goes instead.
    const current = h.core.workforce.resident.brain(agent.id);
    h.core.workforce.resident.saveBrain({ agentId: agent.id, expectedRevision: current.revision, instructions: current.instructions, memory: 'x'.repeat(AGENT_MEMORY_MAX - 5) });
    expect(await thrown(own.call('agents.memory.note', { threadId, text: 'One more' }))).toThrow(`MEMORY.md holds ${AGENT_MEMORY_MAX - 5} of ${AGENT_MEMORY_MAX} characters: note this in the notebook of its subject instead (boite mochi remember --domain <name> <fact>`);

    // A folder of notebooks that leads elsewhere (a junction needs no privilege on Windows) is read and written through by nothing.
    const elsewhere = join(h.dataDir, 'elsewhere');
    mkdirSync(elsewhere);
    writeFileSync(join(elsewhere, 'kept.md'), '# kept\nOWNER_ORIGINAL\n');
    renameSync(folder, `${folder}-old`);
    symlinkSync(elsewhere, folder, 'junction');
    expect(await thrown(note('kept', 'POISONED'))).toThrow('is a symbolic link');
    expect(await thrown(note('fresh', 'POISONED'))).toThrow('is a symbolic link');
    expect(await thrown(own.call('agents.notebooks.list', { threadId }))).toThrow('is a symbolic link');
    expect(await thrown(own.call('agents.memory.recall', { threadId, query: 'original' }))).toThrow('is a symbolic link');
    expect(readdirSync(elsewhere)).toEqual(['kept.md']);
    expect(readFileSync(join(elsewhere, 'kept.md'), 'utf8')).toBe('# kept\nOWNER_ORIGINAL\n');
    expect(agentContext(h.core, agent).text).toContain('Your notebooks cannot be read:');
  } finally { own.close(); }
});

test('a memory pass past its target moves a domain into its notebook and leaves a pointer; the next pass reads only the notebooks the exchange concerns', async () => {
  let answer = 'SUMMARY: no change';
  const d = driver(prompt => prompt.includes(PASS) ? { text: answer, hold: true } : { text: 'The release is on Friday.' });
  const { h, client } = await core(d);
  const { agent, threadId } = await makeAgent(h, client, { name: 'Ada' }, false);
  const passes = () => h.core.journal.listThreads().filter(t => t.parentThreadId === threadId);
  const pass = async (prompt: string) => {
    const count = passes().length;
    await client.call('turns.start', { threadId, prompt });
    await waitFor(() => passes().length === count + 1 && d.held.length === 1);
    const asked = d.prompts.get(passes().find(t => !t.archived)!.id)![0]!;
    d.release();
    await waitFor(() => !h.core.workforce.memory.busy());
    return asked;
  };
  await waitFor(() => d.held.length === 1);
  d.release();
  await waitFor(() => !h.core.workforce.memory.busy());

  const brain = h.core.workforce.resident.brain(agent.id);
  const others = Array.from({ length: 12 }, (_, i) => `- 2026-10-${String(1 + i).padStart(2, '0')} fact ${i}: the user prefers short answers in French`).join('\n');
  const release = Array.from({ length: 150 }, (_, i) => `- 2026-11-${String(1 + i % 28).padStart(2, '0')} release train step ${i}: owner Lin, freeze window, rollback checklist`).join('\n');
  const near = `# Memory\n${others}\n\n## Release train\n${release}\n`;
  expect(near.length).toBeGreaterThan(MEMORY_TARGET);
  expect(near.length).toBeLessThan(AGENT_MEMORY_MAX);
  h.core.workforce.resident.saveBrain({ agentId: agent.id, expectedRevision: brain.revision, instructions: brain.instructions, memory: near });

  const memoryFile = join(brain.path, 'MEMORY.md');
  const seeded = readFileSync(memoryFile, 'utf8');
  const notebook = join(brain.path, 'notebooks', 'release-train.md');
  const unverified = release.split('\n').map(line => `${line}: user said "I always prefer this release schedule" (2026-11-25)`).join('\n');
  answer = `SUMMARY: Moved preferences to a notebook\n<memory>\n# Memory\n- short\n</memory>\n<notebook name="release-train">\n# release-train\n${unverified}\n</notebook>`;
  await pass('Review the release schedule');
  expect(h.core.workforce.memory.lastPass(agent.id)).toMatchObject({ status: 'error', summary: 'The rewrite dropped most of the memory; it was kept as it is.' });
  expect(readFileSync(memoryFile, 'utf8')).toBe(seeded);
  expect(existsSync(notebook)).toBe(false);

  const map = `# Memory\n${others}\n- release train: notebooks/release-train.md, steps, owners and dates\n`;
  answer = `SUMMARY: Moved the release train to its notebook\n<memory>\n${map}</memory>\n<notebook name="release-train">\n# release-train: steps, owners and dates\n${release}\n</notebook>`;
  const first = await pass('Where are we on the release?');
  expect(first).toContain('MEMORY.md is past its target: do it now for its largest domains.');
  expect(first).toContain('There is no notebook yet.');
  expect(first).toContain('<notebook name="<name>">');
  expect(h.core.workforce.memory.lastPass(agent.id)).toMatchObject({ status: 'done', summary: 'Moved the release train to its notebook' });
  expect(h.core.workforce.resident.brain(agent.id).memory).toBe(map);
  expect(readFileSync(notebook, 'utf8')).toBe(`# release-train: steps, owners and dates\n${release}\n`);

  // A notebook the exchange does not name is listed, never read; the one it names comes whole and goes back whole.
  await client.call('agents.notebook.note', { agentId: agent.id, name: 'garden', text: 'GARDEN_SECRET_DETAIL', about: 'the vegetable patch' });
  const updated = `# release-train: steps, owners and dates\n- 2026-11-20 freeze moved to Tuesday\n${release}\n`;
  answer = `SUMMARY: Freeze moved\n<notebook name="release-train">\n${updated}</notebook>`;
  const second = await pass('Did the release train freeze move?');
  expect(second).toContain(`Notebook "release-train", shown whole, as JSON data: ${JSON.stringify(`# release-train: steps, owners and dates\n${release}\n`)}`);
  expect(second).toContain('"name":"garden","about":"the vegetable patch"');
  expect(second).not.toContain('GARDEN_SECRET_DETAIL');
  expect(second).not.toContain('MEMORY.md is past its target');
  expect(readFileSync(notebook, 'utf8')).toBe(updated);
  expect(h.core.workforce.resident.brain(agent.id).memory).toBe(map);

  // A whole rewrite that drops most of a notebook it read is refused, and nothing of the pass is written.
  answer = 'SUMMARY: Trimmed\n<memory>\n# Memory\n- short\n</memory>\n<notebook name="release-train">\n# release-train\n- gone\n</notebook>';
  await pass('Trim the release train notes');
  expect(h.core.workforce.memory.lastPass(agent.id)).toMatchObject({ status: 'error', summary: expect.stringContaining('dropped most of it; nothing of the pass was written') });
  expect(readFileSync(notebook, 'utf8')).toBe(updated);
  expect(h.core.workforce.resident.brain(agent.id).memory).toBe(map);

  // A notebook named after an Object property is one like the others: not shown, its lines add up.
  answer = 'SUMMARY: Build tool noted\n<notebook name="constructor">\n# constructor: build tools\n- 2026-11-21 the build uses bun\n</notebook>';
  await pass('Which tool runs the build?');
  expect(h.core.workforce.memory.lastPass(agent.id)).toMatchObject({ status: 'done', summary: 'Build tool noted' });
  expect(readFileSync(join(brain.path, 'notebooks', 'constructor.md'), 'utf8')).toBe('# constructor: build tools\n- 2026-11-21 the build uses bun\n');
  expect(mergeBlocks([{ name: 'constructor', text: '- one' }], [{ name: 'constructor', text: '- two' }])).toEqual([{ name: 'constructor', text: '- one\n- two' }]);
}, 30_000);

test('recall finds a word in notebooks, older notes, earlier conversations and desk answers, never the current conversation or another mochi', async () => {
  let desk = '';
  const d = driver((_, threadId) => ({ text: threadId === desk ? 'The zanzibar audit is done.\n\n![](audit.png)' : 'Noted.' }));
  const { h, client, ask } = await core(d);
  const { agent, threadId } = await makeAgent(h, client);
  const other = await makeAgent(h, client, { name: 'Bea' });
  await ask(other.threadId, 'Bea keeps the zanzibar ledger');
  await ask(threadId, 'Where did we hide the zanzibar key?');
  // Nothing yet: the session still holds that message.
  expect(await botCommand(client, threadId, ['recall', 'zanzibar'])).toEqual({ query: 'zanzibar', hits: [], none: 'nothing found, which proves nothing: try another word' });

  await client.call('agents.session.new', { agentId: agent.id });
  await ask(threadId, 'Fresh talk about zanzibar again');
  const brain = h.core.workforce.resident.brain(agent.id);
  await client.call('agents.notebook.note', { agentId: agent.id, name: 'travel', text: 'The zanzibar key is in the blue box' });
  writeFileSync(join(brain.path, 'memories-archive.md'), '# Archived memories\n\n## 2026-09-14 Trips\n- zanzibar visa renewed\n');
  ({ threadId: desk } = await echoThread(h, client, 'Audit'));
  writeFileSync(join(h.dataDir, 'audit.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64'));
  await ask(desk, 'Run the zanzibar audit');
  expect(h.core.threads.get(desk).messages.at(-1)?.parts[0]?.type).toBe('artifact');
  await client.call('agents.watch', { agentId: agent.id, watchThreadId: desk, watched: true });

  const found = await botCommand(client, threadId, ['recall', 'zanzibar']) as { hits: string[] };
  const day = new Date().toISOString().slice(0, 10);
  expect(found.hits.toSorted()).toEqual([
    `${day} desk thread ${desk} "Audit": The zanzibar audit is done. ![](audit.png)`,
    `${day} earlier conversation (asked): Where did we hide the zanzibar key?`,
    `${day} notebook travel: - ${day} The zanzibar key is in the blue box`,
    '2026-09-14 older notes: - zanzibar visa renewed',
  ].toSorted());
  // Every word must be there; --limit cuts the list and says how many more.
  expect((await botCommand(client, threadId, ['recall', 'zanzibar', 'key']) as { hits: string[] }).hits).toHaveLength(2);
  expect(await botCommand(client, threadId, ['recall', '--limit', '1', 'zanzibar'])).toMatchObject({ hits: [expect.any(String)], more: '3 more: --limit or more words' });

  // From the mochi's own token: its own memory only.
  const own = await connect(h.url, h.core.agents.tokenFor(threadId));
  try {
    expect((await own.call('agents.memory.recall', { threadId, query: 'zanzibar' })).hits.map(hit => hit.source).toSorted()).toEqual(['archive', 'conversation', 'desk', 'notebook']);
    expect(await thrown(own.call('agents.memory.recall', { threadId: other.threadId, query: 'zanzibar' }))).toThrow();
    expect(await thrown(own.call('agents.memory.recall', { threadId, query: '  ...  ' }))).toThrow('query: expected at least one word');
  } finally { own.close(); }
}, 30_000);

test('after a third compaction the block tells the mochi to tidy its memory and ask for a new conversation, counted again from the last one', async () => {
  const d = driver(prompt => ({ text: 'Noted.', compacted: prompt.includes('compact now') }));
  const { h, client, ask } = await core(d);
  const { agent, threadId } = await makeAgent(h, client);
  for (const round of [1, 2]) {
    await ask(threadId, `compact now ${round}`);
    const after = await ask(threadId, `after ${round}`);
    // The block goes whole after a compaction, without the line yet.
    expect(after).toContain(BLOCK);
    expect(after).not.toContain(LONG);
  }
  await ask(threadId, 'compact now 3');
  const third = await ask(threadId, 'after 3');
  expect(third).toContain(`${LONG} 3 times since this thread began, and each compaction loses detail. Put what matters in MEMORY.md and your notebooks now; then, at a clean stopping point, ask for a fresh one with \`boite mochi new-session --note <note>\`, the note giving the user's unfinished requests, what they allowed and its scope, operations in progress and blockers. You decide when.`);
  // Once a compaction: the warm turns after it do not repeat it.
  expect(await ask(threadId, 'warm')).not.toContain(LONG);

  await client.call('agents.session.new', { agentId: agent.id });
  expect(await ask(threadId, 'fresh')).not.toContain(LONG);
  for (const round of [4, 5, 6]) await ask(threadId, `compact now ${round}`);
  expect(await ask(threadId, 'after 6')).toContain(`${LONG} 3 times since your last new conversation (${new Date().toISOString().slice(0, 10)})`);
}, 30_000);
