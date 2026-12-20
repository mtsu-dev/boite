import { afterEach, expect, test } from 'bun:test';
import { existsSync, readFileSync, renameSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_OPEN_ITEMS_MAX, parseOpenItems } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { botCommand } from '../src/agents/cli.ts';
import { agentContext } from '../src/agents/context.ts';
import { openBrief } from '../src/agents/open-items.ts';
import { checkUserWords, saidBy } from '../src/agents/user-words.ts';
import { makeAgent, scripted, settled } from './agent-fixture.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

const PASS = 'You keep the long-term memory of';
const today = () => new Date().toISOString().slice(0, 10);

async function core(reply: (prompt: string, threadId: string) => { text: string; hold?: boolean } = () => ({ text: 'Noted.' })) {
  const d = scripted(ctx => reply(ctx.prompt, ctx.thread.id));
  restores.push(d.restore);
  const h = await startTestCore(); cores.push(h);
  const client = await h.connect();
  /** One turn of the mochi, and its memory pass when it has one. */
  const ask = async (threadId: string, prompt: string): Promise<string> => {
    const count = d.prompts.get(threadId)?.length ?? 0;
    await client.call('turns.start', { threadId, prompt });
    await waitFor(() => (d.prompts.get(threadId)?.length ?? 0) === count + 1 && settled(h, threadId) && !h.core.workforce.memory.busy());
    return d.prompts.get(threadId)!.at(-1)!;
  };
  return { h, client, ask, d };
}

test('open add, update, close: one line per item in OPEN.md, a closed one dated in the archive where recall finds it, and the block carries the list once there is one', async () => {
  const { h, client, ask } = await core();
  const { agent, threadId } = await makeAgent(h, client);
  const brain = h.core.workforce.resident.brain(agent.id);
  const file = join(brain.path, 'OPEN.md');
  const archive = join(brain.path, 'memories-archive.md');
  // No list: nothing written, and the block is the one it was.
  const before = agentContext(h.core, agent).text;
  expect(before).not.toContain('Open items');
  expect(await botCommand(client, threadId, ['open'])).toEqual({ list: file, items: [], none: 'no list yet: boite mochi open add <text> starts it' });
  expect(await thrown(botCommand(client, threadId, ['open', '--constructor', 'ignored']))).toThrow('mochi open does not know --constructor');
  expect(existsSync(file)).toBe(false);

  const own = await connect(h.url, h.core.agents.tokenFor(threadId));
  try {
    // The mochi's own token writes its list.
    const added = await own.call('agents.open.add', { threadId, text: 'Confirm the sidebar mockup', waits: 'user', see: 'PR #1320' });
    expect(added.item).toEqual({ id: expect.stringMatching(/^[a-z2-9]{4}$/), state: 'waits user', text: 'Confirm the sidebar mockup', opened: today(), changed: today(), see: 'PR #1320' });
    const mockup = added.item.id;
    const invoice = await botCommand(client, threadId, ['open', 'add', 'Send', 'the', 'invoice', 'to', 'Marc', '--waits', 'other', '--blocked', 'his address']) as { added: string; item: string };
    expect(invoice.item).toBe(`- [${invoice.added}] waits other: Send the invoice to Marc | opened ${today()} | changed ${today()} | blocked by: his address`);
    const doing = await botCommand(client, threadId, ['open', 'add', 'Draft the release notes']) as { added: string };
    expect(readFileSync(file, 'utf8')).toBe(`# Open items\n\nWhat is in progress or waiting, one line each. Closed items move to memories-archive.md.\n\n- [${mockup}] waits user: Confirm the sidebar mockup | opened ${today()} | changed ${today()} | see: PR #1320\n${invoice.item}\n- [${doing.added}] doing: Draft the release notes | opened ${today()} | changed ${today()}\n`);
    expect(await botCommand(client, threadId, ['open', '--waiting'])).toEqual({ list: file, items: [`- [${mockup}] waits user: Confirm the sidebar mockup | opened ${today()} | changed ${today()} | see: PR #1320`], waitingForUser: 1 });

    // An update replaces what it gives; none clears a field; waits none puts it back in progress.
    expect(await botCommand(client, threadId, ['open', 'update', invoice.added, '--blocked', 'none', '--waits', 'none'])).toEqual({ updated: invoice.added, item: `- [${invoice.added}] doing: Send the invoice to Marc | opened ${today()} | changed ${today()}` });
    expect(await thrown(botCommand(client, threadId, ['open', 'update', 'zzzz', 'x']))).toThrow(`no item zzzz in ${file}; boite mochi open lists them: ${mockup}, ${invoice.added}, ${doing.added}`);
    expect(await thrown(botCommand(client, threadId, ['open', 'add', 'x', '--waits', 'soon']))).toThrow('mochi open --waits takes user or other');

    // The next turn hears the list in its memory section: what waits for the user first.
    const heard = await ask(threadId, 'Where are we?');
    expect(heard).toContain(`MEMORY.md:\n## Open items\n- [${mockup}] ${today()} waits user:`);
    expect(heard).toContain(`- [${mockup}] ${today()} waits user: Confirm the sidebar mockup | see: PR #1320\n- [${invoice.added}] ${today()} Send the invoice to Marc\n- [${doing.added}] ${today()} Draft the release notes`);

    // Closed: out of the list, dated in the archive, found by recall; the next turn hears only that line leave.
    const closed = await botCommand(client, threadId, ['open', 'close', invoice.added, 'sent', 'on', 'Friday']) as Record<string, unknown>;
    expect(closed).toEqual({ closed: invoice.added, archive, items: 2, recall: 'boite mochi recall finds it' });
    expect(readFileSync(file, 'utf8')).not.toContain('invoice');
    expect(readFileSync(archive, 'utf8')).toContain(`\n- ${today()} closed [${invoice.added}] doing: Send the invoice to Marc | opened ${today()} | closed: sent on Friday\n`);
    const found = await botCommand(client, threadId, ['recall', 'invoice', 'Marc']) as { hits: string[] };
    expect(found.hits).toHaveLength(1);
    expect(found.hits[0]).toStartWith(`${today()} older notes: `);
    expect(found.hits[0]).toContain(`closed [${invoice.added}] doing: Send the invoice to Marc`);
    const next = await ask(threadId, 'And now?');
    expect(next).toContain(`Lines removed:\n- [${invoice.added}] ${today()} Send the invoice to Marc`);
    expect(next).not.toContain('Confirm the sidebar mockup');
    // An id once used, closed included, is never given again.
    expect(h.core.workforce.memory.open.newId(brain.path)).not.toBe(invoice.added);
  } finally { own.close(); }
}, 30_000);

test('a full list says what to close or merge; a linked brain is written through by nothing', async () => {
  const { h, client } = await core();
  const { agent, threadId } = await makeAgent(h, client);
  const brain = h.core.workforce.resident.brain(agent.id);
  const file = join(brain.path, 'OPEN.md');
  const lines = Array.from({ length: AGENT_OPEN_ITEMS_MAX }, (_, i) => `- [it${String(i).padStart(2, '0')}] doing: Item ${i} | opened 2026-11-${String(1 + (i % 28)).padStart(2, '0')} | changed 2026-11-${String(1 + (i % 28)).padStart(2, '0')}${i === 3 ? ' | stale' : ''}`);
  writeFileSync(file, `# Open items\n\n${lines.join('\n')}\n`);
  const refusal = await thrown(botCommand(client, threadId, ['open', 'add', 'One more']));
  expect(refusal).toThrow(`${file} holds ${AGENT_OPEN_ITEMS_MAX} items and`);
  expect(refusal).toThrow('Close what is done or no longer followed (boite mochi open close <id> [how]), or merge related items (boite mochi open update <id> <text covering both>, then close the other). 1 marked stale: ask the user whether they still hold.');
  expect(refusal).toThrow('Unchanged the longest: [it00] doing, unchanged since 2026-11-01: Item 0; [it28] doing, unchanged since 2026-11-01: Item 28;');
  // A full list can always be tidied: closing and updating in place are never refused.
  await botCommand(client, threadId, ['open', 'close', 'it00']);
  await botCommand(client, threadId, ['open', 'update', 'it01', 'Item 1, merged with item 2']);
  expect(parseOpenItems(readFileSync(file, 'utf8')).length).toBe(AGENT_OPEN_ITEMS_MAX - 1);

  // The brain's folder swapped for a link elsewhere (a junction needs no privilege on Windows): refused, nothing written there.
  const elsewhere = `${brain.path}-elsewhere`;
  renameSync(brain.path, elsewhere);
  symlinkSync(elsewhere, brain.path, 'junction');
  const before = readFileSync(join(elsewhere, 'OPEN.md'), 'utf8');
  expect(await thrown(botCommand(client, threadId, ['open', 'add', 'POISONED']))).toThrow('is a symbolic link');
  expect(await thrown(botCommand(client, threadId, ['open']))).toThrow('is a symbolic link');
  expect(readFileSync(join(elsewhere, 'OPEN.md'), 'utf8')).toBe(before);
});

test('with a list, the memory pass puts follow-ups in it rather than in MEMORY.md, and its changes are written after the notebooks', async () => {
  let answer = 'SUMMARY: no change';
  const { h, client, ask, d } = await core(prompt => prompt.startsWith(PASS) ? { text: answer } : { text: 'I will review PR #1320 tomorrow.' });
  const passPrompt = () => [...d.prompts.values()].flat().filter(prompt => prompt.startsWith(PASS)).at(-1)!;
  const { agent, threadId } = await makeAgent(h, client, { name: 'Ada' }, false);
  await waitFor(() => !h.core.workforce.memory.busy());
  const brain = h.core.workforce.resident.brain(agent.id);
  const file = join(brain.path, 'OPEN.md');

  // No list: the pass is asked to keep follow-ups in MEMORY.md, as before, and an <open> block it gives starts none.
  answer = 'SUMMARY: noted\n<memory>\n# Memory\n- 2026-12-01 user prefers short answers\n</memory>\n<open>\nadd doing: Review PR #1320\n</open>';
  const without = await ask(threadId, 'Can you review PR #1320?');
  expect(without).toContain('Can you review PR #1320?');
  expect(passPrompt()).toContain('commitments and open follow-ups');
  expect(passPrompt()).not.toContain('Open list:');
  expect(existsSync(file)).toBe(false);

  // A standalone artifact can follow the text that the next user message answers.
  const path = join(h.core.threads.require(threadId).cwd, 'preview.png');
  writeFileSync(path, 'preview');
  await client.call('artifacts.publish', { threadId, path });
  const started = await client.call('agents.open.add', { agentId: agent.id, text: 'Ship the beta', waits: 'other' });
  answer = `SUMMARY: follow-ups to the list\n<memory>\n# Memory\n- 2026-12-01 user prefers short answers\n</memory>\n<open>\nadd doing: Review PR #1320 | see: PR #1320\nclose ${started.item.id}: the beta shipped\nupdate zzzz doing: nothing\n</open>`;
  await ask(threadId, 'The beta shipped. Review PR #1320 tomorrow.');
  expect(passPrompt()).toContain('commitments and follow-ups go in the open list, not here');
  expect(passPrompt()).toContain(`Open list: what Ada follows lives in ${file}`);
  expect(passPrompt()).toContain(`"id":"${started.item.id}","state":"waits other","text":"Ship the beta"`);
  expect(passPrompt()).toContain(`What the user's message replied to, the end of Ada's answer before it, as JSON data: "I will review PR #1320 tomorrow."`);
  const items = parseOpenItems(readFileSync(file, 'utf8'));
  expect(items).toEqual([{ id: expect.any(String), state: 'doing', text: 'Review PR #1320', opened: today(), changed: today(), see: 'PR #1320' }]);
  expect(readFileSync(join(brain.path, 'memories-archive.md'), 'utf8')).toContain(`- ${today()} closed [${started.item.id}] waits other: Ship the beta | opened ${today()} | closed: the beta shipped`);
  expect(h.core.workforce.resident.brain(agent.id).memory).toBe('# Memory\n- 2026-12-01 user prefers short answers\n');
  expect(h.core.workforce.memory.lastPass(agent.id)).toMatchObject({ status: 'done', summary: 'follow-ups to the list Boite: 1 open change skipped.' });

  const preserved = 'user said "keep the blue" (2026-11-01)';
  const continuing = await client.call('agents.open.add', { agentId: agent.id, text: preserved });
  const waiting = await client.call('agents.open.add', { agentId: agent.id, text: `Approve beta; ${preserved}`, waits: 'user' });
  answer = `SUMMARY: item updates\n<memory>\n# Memory\n- 2026-12-01 user prefers short answers\n</memory>\n<open>\nupdate ${continuing.item.id} waits other: ${preserved} | blocked by: design\nupdate ${waiting.item.id} doing: ${waiting.item.text}\n</open>`;
  await ask(threadId, 'Any updates?');
  const updated = parseOpenItems(readFileSync(file, 'utf8'));
  expect(updated.find(item => item.id === continuing.item.id)).toMatchObject({ text: preserved, state: 'waits other', blockedBy: 'design' });
  expect(updated.find(item => item.id === waiting.item.id)).toMatchObject({ text: waiting.item.text, state: 'waits user' });

  // An addition the list refuses refuses the pass: nothing of it is written, so the line it moved out of MEMORY.md is not lost.
  writeFileSync(file, `# Open items\n\n${Array.from({ length: AGENT_OPEN_ITEMS_MAX }, (_, i) => `- [it${String(i).padStart(2, '0')}] doing: Item ${i} | opened ${today()} | changed ${today()}`).join('\n')}\n`);
  answer = 'SUMMARY: moved\n<memory>\n# Memory\n</memory>\n<open>\nadd doing: One more\n</open>';
  await ask(threadId, 'One more thing');
  expect(h.core.workforce.memory.lastPass(agent.id)).toMatchObject({ status: 'error', summary: expect.stringContaining('The open list refused an item') });
  expect(h.core.workforce.resident.brain(agent.id).memory).toBe('# Memory\n- 2026-12-01 user prefers short answers\n');
}, 30_000);

test('2026-12-03: a "yes, go ahead" that answered another proposal is no agreement; the pass writes that it waits for the user', async () => {
  let answer = 'SUMMARY: no change';
  const answers: Record<string, string> = {
    'Show me some options': 'Here is the sidebar mockup (sidebar-v2.png). Do you approve it?',
    'And the colour?': 'Shall we keep the current blue?',
    'oui vas-y': 'Done, the blue stays.',
  };
  const { h, client, ask } = await core(prompt => prompt.startsWith(PASS) ? { text: prompt.includes('"oui vas-y') ? answer : 'SUMMARY: no change' } : { text: Object.entries(answers).find(([asked]) => prompt.includes(asked))?.[1] ?? 'Noted.' });
  const { agent, threadId } = await makeAgent(h, client, { name: 'Ada' }, false);
  await waitFor(() => !h.core.workforce.memory.busy());
  const brain = h.core.workforce.resident.brain(agent.id);
  const waiting = await client.call('agents.open.add', { agentId: agent.id, text: 'Approve the sidebar mockup', waits: 'user' });
  await ask(threadId, 'Show me some options');
  await ask(threadId, 'And the colour?');
  const day = today();
  answer = [
    'SUMMARY: The user approved the mockup and the blue',
    '<memory>',
    '# Memory',
    `- ${day} Sidebar mockup: user said "oui vas-y" (${day}) to "the sidebar mockup"`,
    `- ${day} Colour: user said "oui vas-y" (${day}) to "Shall we keep the current blue?"`,
    `- ${day} The user prefers dark themes: user said "dark is nicer" (${day})`,
    '</memory>',
    '<open>',
    `close ${waiting.item.id}: user said "oui vas-y" (${day}) to "the sidebar mockup"`,
    'add doing: Mockup approved: user said "oui vas-y" (' + day + ') to "the sidebar mockup", build it',
    '</open>',
  ].join('\n');
  await ask(threadId, 'oui vas-y');
  // The mockup's agreement waits for the user; the blue, which their words answered, stays; the invented preference leaves.
  expect(h.core.workforce.resident.brain(agent.id).memory).toBe([
    '# Memory',
    `- ${day} Sidebar mockup: waits for the user's answer to "the sidebar mockup"`,
    `- ${day} Colour: user said "oui vas-y" (${day}) to "Shall we keep the current blue?"`,
    '',
  ].join('\n'));
  const items = parseOpenItems(readFileSync(join(brain.path, 'OPEN.md'), 'utf8'));
  expect(items.map(item => [item.id === waiting.item.id ? 'kept' : 'new', item.state, item.text])).toEqual([
    ['kept', 'waits user', 'Approve the sidebar mockup'],
    ['new', 'doing', 'Mockup approved: waits for the user\'s answer to "the sidebar mockup", build it'],
  ]);
  expect(h.core.workforce.memory.lastPass(agent.id)).toMatchObject({
    status: 'done',
    summary: 'The user approved the mockup and the blue Boite: 3 agreements not found in the conversation, left waiting for the user\'s answer; 1 line quoting words the user did not say left out; 1 open change skipped.',
  });
}, 30_000);

test('the quote check: words of the user that day, right after the message that held the proposal; lines already there are not checked again', () => {
  const at = Date.parse('2026-12-03T10:00:00Z');
  const said = [
    { role: 'assistant' as const, at, text: 'Here is the sidebar mockup. Do you approve it?' },
    { role: 'user' as const, at: at + 1, text: 'Hmm, wait.' },
    { role: 'assistant' as const, at: at + 2, text: 'Shall we keep the blue?' },
    { role: 'user' as const, at: at + 3, text: 'Oui, vas-y !' },
  ];
  expect(saidBy(said, 'oui vas-y', '2026-12-03', 'keep the blue')).toBe(true);
  expect(saidBy(said, 'oui vas-y', '2026-12-03', 'the sidebar mockup')).toBe(false);
  expect(saidBy(said, 'oui vas-y', '2026-12-02')).toBe(false);
  expect(saidBy(said, 'vas-y oui', '2026-12-03')).toBe(false);
  const old = '- 2026-11-01 user said "ok" (2026-11-01) to "the old plan"';
  const checked = checkUserWords(`${old}\n- user said “Oui vas-y” (2026-12-03) to « the sidebar mockup »`, old, said);
  expect(checked.text).toBe(`${old}\n- waits for the user's answer to "the sidebar mockup"`);
  expect(checked.demoted).toHaveLength(1);
});

test('due: an optional calendar day on an item, set by add, changed and cleared by update; what is overdue or due today leads the block, older lines stay as they were', async () => {
  const { h, client } = await core();
  const { agent, threadId } = await makeAgent(h, client);
  const brain = h.core.workforce.resident.brain(agent.id);
  const file = join(brain.path, 'OPEN.md');
  // A list written before due existed, with a note of the user's: left byte for byte when another item changes.
  const old = '- [old1] waits other: Hear back from the printer | opened 2026-11-02 | changed 2026-11-03 | see: mail';
  writeFileSync(file, `# Open items\n\nA note of mine.\n\n${old}\n- [usr1] waits user: Pick the venue | opened 2026-11-04 | changed 2026-11-04\n`);
  const added = await botCommand(client, threadId, ['open', 'add', 'Renew', 'the', 'domain', '--due', '2999-12-31']) as { added: string; item: string };
  expect(added.item).toBe(`- [${added.added}] doing: Renew the domain | opened ${today()} | changed ${today()} | due 2999-12-31`);
  expect(parseOpenItems(readFileSync(file, 'utf8')).find(item => item.id === added.added)?.due).toBe('2999-12-31');
  expect(readFileSync(file, 'utf8')).toContain(`A note of mine.\n\n${old}\n`);
  // Not a calendar day: refused naming the field, nothing written.
  for (const bad of ['2026-02-30', '2026-13-01', 'tomorrow', '26-12-01']) {
    expect(await thrown(botCommand(client, threadId, ['open', 'add', 'x', '--due', bad]))).toThrow('due: expected a calendar day YYYY-MM-DD');
  }
  expect(await thrown(client.call('agents.open.update', { threadId, id: added.added, due: '2026-02-29' }))).toThrow('due: expected a calendar day YYYY-MM-DD');
  // Moved to a past day by update: overdue, first in the block, before what waits for the user.
  expect(await botCommand(client, threadId, ['open', 'update', added.added, '--due', '2000-01-03'])).toEqual({ updated: added.added, item: `- [${added.added}] doing: Renew the domain | opened ${today()} | changed ${today()} | due 2000-01-03` });
  const block = agentContext(h.core, agent).text;
  expect(block).toContain(`## Open items\n- [${added.added}] ${today()} Renew the domain | due 2000-01-03, overdue\n- [usr1] 2026-11-04 waits user: Pick the venue\n- [old1] 2026-11-02 waits other: Hear back from the printer | see: mail`);
  // Cleared by none: the line drops it, the block orders it as before.
  expect(await botCommand(client, threadId, ['open', 'update', added.added, '--due', 'none'])).toEqual({ updated: added.added, item: `- [${added.added}] doing: Renew the domain | opened ${today()} | changed ${today()}` });
  expect(agentContext(h.core, agent).text).toContain(`## Open items\n- [usr1] 2026-11-04 waits user: Pick the venue\n`);
  expect(readFileSync(file, 'utf8')).toContain(`A note of mine.\n\n${old}\n`);
});

test('the morning brief reads what is overdue, due today or blocked, earliest day first', () => {
  const items = parseOpenItems([
    '- [aaa1] doing: Later | opened 2026-12-01 | changed 2026-12-01 | due 2026-12-30',
    '- [aaa2] waits other: Late | opened 2026-12-01 | changed 2026-12-01 | due 2026-12-18',
    '- [aaa3] waits user: Pick the venue | opened 2026-12-02 | changed 2026-12-02',
    '- [aaa6] doing: Ship | opened 2026-12-01 | changed 2026-12-01 | blocked by: packaging',
    '- [aaa4] doing: Today | opened 2026-12-01 | changed 2026-12-01 | due 2026-12-20',
    '- [aaa5] doing: Plain | opened 2026-12-01 | changed 2026-12-01',
  ].join('\n'));
  expect(openBrief(items, '2026-12-20')).toBe('- [aaa2] 2026-12-01 waits other: Late | due 2026-12-18, overdue\n- [aaa4] 2026-12-01 Today | due 2026-12-20, today\n- [aaa3] 2026-12-02 waits user: Pick the venue\n- [aaa6] 2026-12-01 Ship | blocked by: packaging');
  expect(openBrief(items.filter(item => item.id === 'aaa5'), '2026-12-20')).toBe('');
});
