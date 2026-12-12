import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { mkdirSync, realpathSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { agentGuide, mochiGuide, OWN_ROUTE, OWN_SETTINGS } from '../src/agent-guide.ts';
import { FINDING_SKILL, MORNING_BRIEF_SKILL, PR_GUARD_SKILL, REPORT_ISSUE_SKILL, WATCHING_ROUTINE_SKILL } from '../src/builtin-skills.ts';
import { BUILTIN_COMMANDS } from '../src/cli-commands.ts';
import { cliHelp } from '../src/cli-help.ts';
import { OWN_PROMPT } from '../src/agents/own-prompt.ts';
import type { CoreClient } from '../src/client.ts';
import { makeAgent, scripted, settled } from './agent-fixture.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

const MOCHI_SKILLS = [MORNING_BRIEF_SKILL, FINDING_SKILL, WATCHING_ROUTINE_SKILL, PR_GUARD_SKILL];
const listed = [...MOCHI_SKILLS, REPORT_ISSUE_SKILL].map(skill => ({ name: skill.name, description: skill.description, path: `/data/skills/${skill.name}/SKILL.md` }));
/** The whole prompt as the richest machine writes it: every skill, the logs hint and Teams. */
const WHOLE = mochiGuide(true, listed, [], true);

/** A literal word of a command line: `open`, `watch|unwatch`; `<id>`, `[key]` and flags end the command. */
const WORD = /^[a-z][a-z-]*(?:\|[a-z][a-z-]*)*$/;
const said = (help: string, word: string) => new RegExp(`(?<![\\w-])${word}(?![\\w-])`).test(help);

/**
 * Whether the CLI answers `boite <command>`: its first word is a built-in, and
 * each action after it is one its help names. A plain command's help is its
 * usage lines, where the action must be the second word of one; a family
 * (browser, secret, team...) has its own page, which must name it.
 */
async function answers(command: string): Promise<boolean> {
  const words: string[] = [];
  for (const word of command.trim().split(/\s+/)) {
    if (!WORD.test(word) || words.length === 3) break;
    words.push(word);
  }
  // `boite <command> help`: the general form, which every built-in answers.
  if (words.length === 0) return command.startsWith('<command> help');
  const [name, action, detail] = words as [string, string?, string?];
  if (!BUILTIN_COMMANDS.has(name)) return false;
  for (const asked of action?.split('|') ?? []) {
    if (asked === 'help') continue;
    const help = await cliHelp([name, asked]);
    // A family's page opens with `boite <name>:` or `boite <name> help`.
    const family = !help.startsWith(`boite ${name} `) || help.startsWith(`boite ${name} help`);
    const usage = help.split('\n').map(line => line.trim()).filter(line => line.startsWith('boite '));
    const found = family ? said(help, asked)
      : usage.some(line => { const [, first, second] = line.split(/\s+/); return first!.split('|').includes(name) && (second?.split('|').includes(asked) ?? false); });
    if (!found) return false;
    for (const more of detail?.split('|') ?? []) if (!said(help, more)) return false;
  }
  return true;
}

test('a mochi\'s prompt says first that it prevails, keeps its sections in order and leaves model and effort to the user', () => {
  const lines = WHOLE.split('\n');
  expect(lines[0]).toBe('# Mochi');
  expect(lines[1]).toContain('This section prevails over coding-session habits');
  const sections = ['## Who you are', '## How you talk', '## What you do alone, what waits for the user', '## Memory, open list, notebooks',
    '## Wakes and findings', '## Threads and delegation', '## Boite tools', '## Settings'].map(title => lines.indexOf(title));
  expect(sections.every(at => at > 0)).toBe(true);
  expect(sections).toEqual([...sections].sort((a, b) => a - b));
  // Model and effort are the user's: no motive to change them, and a rule never to bring them up.
  expect(OWN_SETTINGS).not.toMatch(/\b(model|effort)\b/i);
  expect(WHOLE).toContain(OWN_ROUTE);
  expect(OWN_ROUTE).toMatch(/never comment on them or propose changing them unless the user asks/);
  // The same text for every mochi: nothing in it depends on the agent, the turn or the user's other settings.
  for (const [asyncQuestions, goalTrack, ownDone] of [[true, false, false], [false, true, true]] as const) {
    expect(agentGuide(asyncQuestions, true, listed, true, goalTrack, [], ownDone, true)).toBe(WHOLE);
  }
  // Each longer how-to is a skill that says when to read it and what it is not for, and the prompt names it.
  for (const skill of MOCHI_SKILLS) {
    expect(skill.description).toMatch(/^When: .+\. Not for: .+\.$/);
    expect(WHOLE).toContain(`${skill.name}: ${skill.description}`);
  }
});

test('every boite command the mochi\'s prompt and skills name is one the CLI answers, and none is a coding session\'s', async () => {
  const texts = [WHOLE, ...MOCHI_SKILLS.map(skill => skill.body)];
  const named = [...new Set(texts.flatMap(text => [...text.matchAll(/`boite ([^`]+)`/g)].map(match => match[1]!)))];
  expect(named.length).toBeGreaterThan(30);
  const unknown: string[] = [];
  for (const command of named) if (!await answers(command)) unknown.push(command);
  expect(unknown).toEqual([]);
  // The checker itself refuses a word or an action the CLI does not have.
  for (const wrong of ['mochi forget <fact>', 'memo <fact>', 'secret steal <ref>', 'settings mochi grant <key>']) expect(await answers(wrong)).toBe(false);
  // A mochi has no checkout: what a coding session does in one is not its own.
  for (const text of texts) {
    for (const coding of ['boite where', 'boite diff', 'boite show', 'boite preview', 'boite proof', 'boite todo', 'boite task', 'boite goal',
      'boite device', 'boite window', 'boite desktop', 'boite status', 'boite pr link', 'projects add', 'thread done', 'Stay in the checkout']) expect(text).not.toContain(coding);
    // The echo agent answers a bare "question" with one: a test run would read it as the mochi's.
    expect(text).not.toMatch(/\bquestions?\b/i);
  }
});

let h: TestCore;
let client: CoreClient;
let restore: (() => void) | undefined;
beforeEach(async () => { h = await startTestCore(); client = await h.connect(); });
afterEach(async () => { restore?.(); restore = undefined; await h.stop(); });

const NOTE = 'the instructions your user wrote for their own sessions no longer reach you';

test('the user\'s brain reaches a thread but no mochi; a mochi made before hears once where it is, again after a failed turn, a new one never', async () => {
  const root = join(h.dataDir, 'brain');
  mkdirSync(root);
  writeFileSync(join(root, 'AGENTS.md'), 'BRAIN-WITNESS: answer in French.\n');
  const brain = realpathSync(root);
  await client.call('brain.configure', { path: brain, enabled: true, boiteGuide: true });
  let fail = false;
  const driver = scripted(() => ({ text: 'Noted.', status: fail ? 'error' : 'done' }));
  restore = driver.restore;
  const ask = async (threadId: string, prompt: string) => {
    const before = driver.prompts.get(threadId)?.length ?? 0;
    await client.call('turns.start', { threadId, prompt });
    await waitFor(() => (driver.prompts.get(threadId)?.length ?? 0) > before && settled(h, threadId));
    return driver.prompts.get(threadId)!.slice(before).join('\n');
  };

  const { threadId: plain } = await echoThread(h, client);
  expect(await ask(plain, 'Hello')).toContain('BRAIN-WITNESS');

  const { agent, threadId } = await makeAgent(h, client);
  const first = driver.prompts.get(threadId)!.join('\n');
  expect(first).toContain('Boite: who you are, as a mochi.');
  expect(first).not.toContain('BRAIN-WITNESS');
  expect(first).not.toContain(NOTE);
  expect(await ask(threadId, 'Still there?')).not.toContain(NOTE);

  // The same mochi as one made before its own prompt: nothing marks it told.
  h.core.journal.deleteSetting(`${OWN_PROMPT}${agent.id}`);
  const listing = spyOn(h.core.brain, 'instructionFiles').mockImplementationOnce(() => {
    throw new Error('Temporary instruction listing failure');
  });
  try {
    expect(await ask(threadId, 'Can you hear me?')).not.toContain(NOTE);
  } finally {
    listing.mockRestore();
  }
  fail = true;
  const told = await ask(threadId, 'What changed?');
  expect(told).toContain(NOTE);
  expect(told).toContain(`- ${join(brain, 'AGENTS.md')}\n`);
  expect(told).toMatch(/Copy into your own AGENTS\.md \(.+AGENTS\.md\) only the rules on how to talk to the user/);
  expect(told).not.toContain('BRAIN-WITNESS');
  // That turn failed: it may never have reached the mochi, so the next one carries the note again, and then no other.
  fail = false;
  expect(await ask(threadId, 'Again?')).toContain(NOTE);
  expect(await ask(threadId, 'Once more?')).not.toContain(NOTE);
});
