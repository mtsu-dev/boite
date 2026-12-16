import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import type { AgentProfile } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { runCli } from '../src/cli.ts';
import { agentContext, agentContextIf } from '../src/agents/context.ts';
import { agentValue, echoAccount, makeAgent } from './agent-fixture.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';

/* Mochis see each other as skills are listed: one line each, the conversation read on demand. */

let h: TestCore;
let client: CoreClient;
beforeEach(async () => { h = await startTestCore(); client = await h.connect(); h.core.workforce.setLimits({ paused: true }); });
afterEach(async () => { await h.stop(); });

const HEAD = 'The other mochis, one line each';
const profileOf = (id: string) => h.core.workforce.records.get('profile', id) as AgentProfile;
async function save(agent: AgentProfile, over: Partial<AgentProfile>): Promise<AgentProfile> {
  const { id, revision, createdAt: _c, updatedAt: _u, ...value } = profileOf(agent.id);
  return client.call('agents.profile.save', { id, expectedRevision: revision, value: { ...value, ...over } });
}
async function cli(args: string[], threadId: string) {
  let out = '', err = '';
  const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) }, cwd: h.dataDir });
  // Bun 1.4.2 on Windows can free a closed socket's poll request twice when the next connection opens in the same tick.
  await Bun.sleep(5);
  return { code, out, err };
}

test('a mochi reads every other mochi in one line, its own block changes only in that section, and a letter to the address reaches it', async () => {
  const ada = await makeAgent(h, client);
  // Alone, the block says nothing of other mochis.
  expect(agentContext(h.core, profileOf(ada.agent.id)).text).not.toContain(HEAD);
  const before = agentContextIf(h.core, profileOf(ada.agent.id), null)!;
  // Nor does its hash: a core that brings the roster leaves the block of a mochi alone as it was.
  expect(Object.keys(before.fingerprints)).not.toContain('Mochis');

  const path = join(h.dataDir, 'papers');
  mkdirSync(path, { recursive: true });
  const papers = await client.call('projects.add', { path, name: 'Papers' });
  const iris = await makeAgent(h, client, { name: 'Iris', domain: 'Keeps the household\npaperwork', projectIds: [papers.id] });

  const line = `- Iris (${iris.threadId}): Keeps the household paperwork. Projects: Papers.`;
  const adaBlock = agentContext(h.core, profileOf(ada.agent.id)).text;
  expect(adaBlock).toContain(`${HEAD}`);
  expect(adaBlock).toContain(line);
  const irisBlock = agentContext(h.core, profileOf(iris.agent.id)).text;
  expect(irisBlock).toContain(`- Ada (${ada.threadId}): Open source.`);
  expect(irisBlock).not.toContain(`- Iris (`);

  // A warm session hears the new section alone, not the whole block again.
  const warm = agentContextIf(h.core, profileOf(ada.agent.id), before)!;
  expect(warm.text).toStartWith('Boite: the named mochi sections below replace their previous versions.');
  expect(warm.text).toContain(`Mochis:\n${HEAD}`);
  expect(warm.text).not.toContain('Your brain is');

  // A paused mochi says so; an archived one leaves the list, and the section with it.
  await save(iris.agent, { status: 'paused' });
  expect(agentContext(h.core, profileOf(ada.agent.id)).text).toContain(`${line} Paused.`);
  const listed = agentContextIf(h.core, profileOf(ada.agent.id), null)!;

  // The address is one `boite send` takes from a mochi's thread, as the roster head names it.
  expect(adaBlock).toContain('`boite send <address> <text>` wakes it');
  const sent = await cli(['send', iris.threadId, 'The tax letter is in Papers.'], ada.threadId);
  expect(sent.err).toBe('');
  expect(sent.code).toBe(0);
  await waitFor(() => h.core.journal.db.query("SELECT 1 FROM coordination_letters WHERE thread_id = ? AND direction = 'in' AND data LIKE ?").get(iris.threadId, '%tax letter%') !== null);

  await save(iris.agent, { status: 'archived' });
  expect(agentContext(h.core, profileOf(ada.agent.id)).text).not.toContain(HEAD);
  const emptied = agentContextIf(h.core, profileOf(ada.agent.id), listed)!;
  expect(emptied.text).toContain('Mochis:\n(none)');
  // Said once: the next turn hears nothing more of it.
  expect(agentContextIf(h.core, profileOf(ada.agent.id), emptied)).toBeNull();
});

test('the roster stops at its cap and counts the mochis it leaves out', async () => {
  const ada = await makeAgent(h, client);
  const account = echoAccount(h);
  for (let index = 0; index < 20; index += 1) await client.call('agents.profile.save', { value: agentValue(account, { name: `Helper ${index}`, domain: 'x'.repeat(400) }) });
  const block = agentContext(h.core, profileOf(ada.agent.id)).text;
  const section = block.slice(block.indexOf(HEAD), block.indexOf('\n\n', block.indexOf(HEAD)));
  expect(section.length).toBeLessThanOrEqual(3_000 + 40);
  expect(section).toMatch(/\n\d+ more not shown\.$/);
  // A role is cut to one line of 200 characters.
  expect(section).toContain(`${'x'.repeat(197)}...`);
});
