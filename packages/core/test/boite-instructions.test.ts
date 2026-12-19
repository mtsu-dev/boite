import { afterEach, beforeEach, expect, test } from 'bun:test';
import { BOITE_INSTRUCTION_BLOCKS, BOITE_INSTRUCTION_MAX, CHAT_VISUALS, SHORT_ANSWERS, UNASKED_CHOICES, defaultInstruction, type BoiteInstructionBlock } from '@boite/contracts';
import { mochiGuide } from '../src/agent-guide.ts';
import { coordinationGuide } from '../src/coordination-letter.ts';
import { subagentGuide, subagentRole } from '../src/delegation/guide.ts';
import { pauseLine } from '../src/delegation/pauses.ts';
import { stepRole } from '../src/workflows/prompt.ts';
import { setDriver } from '../src/drivers/index.ts';
import { echoDriver } from '../src/drivers/echo.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore;
beforeEach(async () => { h = await startTestCore({ boiteGuide: true }); });
afterEach(async () => { await h.stop(); });

const INTRO = 'You run in Boite: Markdown chat on desktop and phone, with a panel and process tracing. `boite help` lists commands.';

test('an edit replaces its block in the prompt an echo turn receives, empty leaves it out, reset restores the default', async () => {
  const owner = await h.connect();
  const prompts: string[] = [];
  const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
    prompts.push(ctx.prompt);
    return echoDriver.startTurn({ ...ctx, prompt: 'Hello' });
  } });
  // Each run starts a conversation: the guide is said when its session starts.
  const fresh = async () => {
    const { threadId } = await echoThread(h, owner);
    const turn = await owner.call('turns.start', { threadId, prompt: 'Hello' });
    await waitFor(() => h.core.journal.listTurns(threadId).find(t => t.id === turn.id)?.status === 'done');
    return prompts.at(-1)!;
  };
  try {
    await owner.call('settings.set', { shortAnswers: true });
    // The note under the answer is an experiment: off, its line stays out of the prompt.
    const off = await fresh();
    expect(off).not.toContain(UNASKED_CHOICES);
    expect(off).not.toContain('boite report "<title>"');
    await owner.call('settings.set', { decisionsNote: true });
    const decisions = await fresh();
    expect(decisions).toContain(UNASKED_CHOICES);
    expect(decisions).not.toContain('boite report "<title>"');
    await owner.call('settings.set', { incidents: true });
    const before = await fresh();
    expect(before).toStartWith(INTRO);
    expect(before).toContain('Use a wait command or completion event. Avoid sleep loops.');
    expect(before).toContain('check that the returned file exists before use');
    expect(before).toContain(CHAT_VISUALS);
    expect(before).toContain('boite report "<title>"');
    // Said once, right after the visuals it extends: the note under the answer is a fence like them.
    expect(before).toContain(`\n${UNASKED_CHOICES}\n`);
    expect(before).toContain(SHORT_ANSWERS);
    expect(before).toContain('Boite coordination: `boite threads` lists the threads you can reach');

    await owner.call('settings.set', { boiteInstructions: { 'agent.intro': 'You run in Boite, my way.', 'agent.visuals': '', 'every.shortAnswers': 'Answer in one line.', 'coordination.guide': 'Coordinate my way.' } });
    const edited = await fresh();
    expect(edited).toStartWith('You run in Boite, my way.\n`boite where`');
    expect(edited).not.toContain(INTRO);
    expect(edited).not.toContain('Visuals need no command');
    expect(edited).toContain(UNASKED_CHOICES);
    expect(edited).not.toContain(SHORT_ANSWERS);
    expect(edited).toContain('Answer in one line.\n\n');
    expect(edited).toContain('\nBoite coordination: Coordinate my way.');
    expect(edited).not.toContain('`boite threads` lists the threads you can reach');
    expect(edited.indexOf('Answer in one line.')).toBeLessThan(edited.indexOf('User request:'));

    // Resetting one block keeps the others edited.
    await owner.call('settings.set', { boiteInstructions: { 'agent.visuals': '' } });
    const one = await fresh();
    expect(one).toStartWith(INTRO);
    expect(one).toContain(SHORT_ANSWERS);
    expect(one).not.toContain('Visuals need no command');

    await owner.call('settings.set', { boiteInstructions: {} });
    expect(await fresh()).toBe(before);
  } finally { restore(); }
});

test('the setting names the field and what it expects when it refuses an edit', async () => {
  const owner = await h.connect();
  expect(await thrown(owner.call('settings.set', { boiteInstructions: { 'agent.nope': 'x' } }))).toThrow('boiteInstructions.agent.nope must be the id of an editable block');
  // A block built from live data is shown, never replaced.
  expect(await thrown(owner.call('settings.set', { boiteInstructions: { 'delegation.role': 'x' } }))).toThrow('boiteInstructions.delegation.role must be the id of an editable block');
  expect(await thrown(owner.call('settings.set', { boiteInstructions: { 'agent.intro': 3 as never } }))).toThrow('boiteInstructions.agent.intro must be a string');
  expect(await thrown(owner.call('settings.set', { boiteInstructions: { 'agent.intro': 'x'.repeat(BOITE_INSTRUCTION_MAX + 1) } }))).toThrow(`boiteInstructions.agent.intro must be at most ${BOITE_INSTRUCTION_MAX} characters`);
  expect(await thrown(owner.call('settings.set', { boiteInstructions: ['x'] as never }))).toThrow('boiteInstructions must be an object of block id to text');
  expect((await owner.call('settings.get', {})).boiteInstructions).toBeUndefined();
  // Windows line endings are stored as the agent reads them.
  expect((await owner.call('settings.set', { boiteInstructions: { 'agent.where': 'a\r\nb' } })).boiteInstructions).toEqual({ 'agent.where': 'a\nb' });
});

test('two clients saving different blocks from the same state keep both; a per-block reset leaves the others', async () => {
  const first = await h.connect();
  const second = await h.connect();
  await first.call('settings.set', { boiteInstructions: { 'agent.web': 'Web my way.' } });
  await first.call('settings.boiteInstruction', { id: 'agent.intro', text: 'Intro from the desktop.' });
  await second.call('settings.boiteInstruction', { id: 'agent.where', text: 'Checkout from the phone.' });
  expect(h.core.settings.get().boiteInstructions).toEqual({ 'agent.web': 'Web my way.', 'agent.intro': 'Intro from the desktop.', 'agent.where': 'Checkout from the phone.' });
  const reset = await second.call('settings.boiteInstruction', { id: 'agent.intro', text: null });
  expect(reset.boiteInstructions).toEqual({ 'agent.web': 'Web my way.', 'agent.where': 'Checkout from the phone.' });
  // Reset all stays one explicit save of the whole map.
  expect((await first.call('settings.set', { boiteInstructions: {} })).boiteInstructions).toEqual({});
  expect(await thrown(first.call('settings.boiteInstruction', { id: 'delegation.role', text: 'x' }))).toThrow('boiteInstructions.delegation.role must be the id of an editable block');
  expect(await thrown(first.call('settings.boiteInstruction', { id: 'agent.intro', text: 3 as never }))).toThrow('text must be a string, or null to reset the block');
  expect(await thrown(first.call('settings.boiteInstruction', { id: 'agent.intro', text: 'x'.repeat(BOITE_INSTRUCTION_MAX + 1) }))).toThrow(`boiteInstructions.agent.intro must be at most ${BOITE_INSTRUCTION_MAX} characters`);
});

test('a paused coordination with its guide emptied keeps the pause notice and the contact lines', () => {
  const emptied = coordinationGuide(true, true, 'none', { 'coordination.guide': '' });
  expect(emptied).toBe(`\n${defaultInstruction('coordination.paused')}. ${defaultInstruction('coordination.contactsList')} ${defaultInstruction('coordination.contactsLimits')}\n`);
  expect(coordinationGuide(false, false, 'none', { 'coordination.guide': '' })).toBe('');
  expect(coordinationGuide(true, false, 'none')).toStartWith(`\n${defaultInstruction('coordination.paused')}: \`boite threads\``);
});

/** A read-only template with its `{value}` labels filled, as the core writes it for one conversation. */
const filled = (id: Parameters<typeof defaultInstruction>[0], values: Record<string, string>) =>
  defaultInstruction(id).replace(/\{([^}]+)\}/g, (_, label: string) => values[label] ?? `{${label}}`);

test('every read-only block shows the full text the core writes, its per-conversation values labelled', () => {
  expect(filled('delegation.role', { 'parent thread': 'thr_parent', 'worktree path': '/w', branch: 'b' })).toBe(subagentRole('thr_parent', { path: '/w', branch: 'b' }));
  expect(filled('delegation.workflowStep', { 'step key': 'scan#1', 'run id': 'run_1' })).toBe(stepRole('run_1', 'scan#1', false));
  for (const [by, id] of [['agent', 'delegation.pausedByAgent'], ['restart', 'delegation.pausedByRestart'], ['stop', 'delegation.pausedByStop'], ['owner', 'delegation.pausedByOwner']] as const) {
    expect(defaultInstruction(id)).toBe(pauseLine({ by }));
  }
  const spawn = subagentGuide({ enabled: true, paused: false, profiles: [] }, false).split('\n').find(line => line.startsWith('- boite delegate spawn'));
  expect(spawn).toBe(defaultInstruction('delegation.spawn'));
  expect(filled('agent.plugins', { command: 'notes', usage: '<text>', 'command description': 'Saves a note.', 'skill name': 'notes', 'skill description': 'Takes notes.', 'SKILL.md path': '/p/SKILL.md', 'plugin name': 'Notes', 'plugin prompt': 'Keep notes short.' }))
    .toBe('Plugin commands, run in your directory like any boite command:\n`boite notes <text>`: Saves a note.\nPlugin skills. Read the named SKILL.md before using one.\nnotes: Takes notes.\nFile: /p/SKILL.md\nFrom the Notes plugin: Keep notes short.');
  for (const block of BOITE_INSTRUCTION_BLOCKS.filter(b => !b.editable)) expect(block.text).not.toMatch(/^<|<(the|who|what each|its checkout)/);
});

test('every other form of a read-only block is a fragment the core builds that block with', () => {
  const variants = (id: string) => (BOITE_INSTRUCTION_BLOCKS as readonly BoiteInstructionBlock[]).find(block => block.id === id)?.variants?.map(variant => variant.text) ?? [];
  const [onlyModel, onlyModelProfiles, profiles, machineOption, machines] = variants('delegation.spawn');
  const spawnLine = (guide: string) => guide.split('\n').find(line => line.startsWith('- boite delegate spawn'))!;
  expect(spawnLine(subagentGuide({ enabled: true, paused: false, profiles: [], anyModel: false }, false))).toContain(onlyModel!);
  const limited = spawnLine(subagentGuide({ enabled: true, paused: false, anyModel: false, profiles: [{ id: 'fast', name: 'Fast', providerId: 'claude', accountId: 'a', model: 'haiku', effort: null }] }, true));
  for (const fragment of [onlyModelProfiles!, profiles!.replace('{profiles}', 'fast=claude/haiku'), machineOption!, machines!]) expect(limited).toContain(fragment);

  const [shared, remote, remoteLimits, stays] = variants('delegation.role');
  expect(subagentRole('thr_parent', undefined)).toContain(shared!);
  const elsewhere = subagentRole('thr_parent', { path: '/w', branch: 'b' }, 'studio');
  for (const fragment of [remote!.replace('{parent thread}', 'thr_parent').replace('{machine}', 'studio'), remoteLimits!, stays!]) expect(elsewhere).toContain(fragment);
  expect(remoteLimits).toContain('threads');

  const [structured, structuredElsewhere] = variants('delegation.workflowStep');
  expect(stepRole('run_1', 'scan#1', true)).toContain(structured!);
  expect(structured).toContain("boite workflow output '<json>'");
  expect(stepRole('run_1', 'scan#1', true, true)).toContain(structuredElsewhere!);
});

test('a mochi guide with every block emptied and nothing installed is empty, not blank lines', () => {
  const emptied = Object.fromEntries(BOITE_INSTRUCTION_BLOCKS.filter(block => block.id.startsWith('mochi.') && block.editable).map(block => [block.id, '']));
  expect(mochiGuide(false, [], [], false, emptied)).toBe('');
  expect(mochiGuide(false, [], [], false, {})).toEndWith('\n\n');
});
