import { afterEach, beforeEach, expect, test } from 'bun:test';
import { BOITE_INSTRUCTION_MAX, CHAT_VISUALS, SHORT_ANSWERS } from '@boite/contracts';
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
    const before = await fresh();
    expect(before).toStartWith(INTRO);
    expect(before).toContain(CHAT_VISUALS);
    expect(before).toContain(SHORT_ANSWERS);
    expect(before).toContain('Boite coordination: `boite threads` (state/completion/pause/archive)');

    await owner.call('settings.set', { boiteInstructions: { 'agent.intro': 'You run in Boite, my way.', 'agent.visuals': '', 'every.shortAnswers': 'Answer in one line.', 'coordination.guide': 'Coordinate my way.' } });
    const edited = await fresh();
    expect(edited).toStartWith('You run in Boite, my way.\n`boite where`');
    expect(edited).not.toContain(INTRO);
    expect(edited).not.toContain('Visuals need no command');
    expect(edited).not.toContain(SHORT_ANSWERS);
    expect(edited).toContain('Answer in one line.\n\n');
    expect(edited).toContain('\nBoite coordination: Coordinate my way.');
    expect(edited).not.toContain('`boite threads` (state/completion/pause/archive)');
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
