import { afterEach, expect, spyOn, test } from 'bun:test';
import type { AgentContact, ThreadSummary } from '@boite/contracts';
import { connect } from '../src/client.ts';
import type { Coordination } from '../src/coordination.ts';
import { echoThread, startTestCore, type TestCore } from './harness.ts';

const cores: TestCore[] = [];
afterEach(async () => { for (const core of cores.splice(0)) await core.stop(); });

type Directory = (projectId?: string) => AgentContact[];

/** The directory as it was read before the contact query: every live thread, filtered and sorted in JavaScript. */
function wholeRows(h: TestCore): Directory {
  const coordination = h.core.coordination;
  return projectId => h.core.journal.listThreads(projectId, { includeArchived: false })
    .filter(t => { const config = coordination.config(t.id); return !t.teamId && !t.councilId && config.mode !== 'off' && (projectId !== undefined || config.remote); })
    .sort((a, b) => b.updatedAt - a.updatedAt).slice(0, 100).map(t => coordination.describe(t.id));
}

// Saved values `Journal.getSetting` hands back as they are, falsy ones included.
const CONFIGS = [
  null, '{"mode":"brief","resources":"r","remote":true,"paused":false}', '{"mode":"off","resources":"","remote":true,"paused":false}',
  '{"mode":"team","resources":"","remote":false,"paused":true}', 'null', 'false', 'true', '0', '-0', '0.0', '1', '""', '"off"', '"x"', '[]', '{}',
  '{"mode":"off"}', '{"mode":"OFF","remote":true}', '{"mode":1,"remote":1}', '{"remote":0}', '{"remote":0.5}', '{"remote":""}', '{"remote":"no"}',
  '{"remote":[]}', '{"remote":{}}', '{"remote":null}', '{"mode":"brief","remote":true,"paused":"yes"}', '{"mode":"brief","remote":true,"paused":1}',
  // Deeper than SQLite's JSON parser goes.
  `{"mode":"off","remote":true,"x":${'['.repeat(1100)}0${']'.repeat(1100)}}`, `{"mode":"brief","remote":false,"x":${'['.repeat(1100)}0${']'.repeat(1100)}}`,
  `{"mode":"brief","remote":true,"x":${'['.repeat(1100)}0${']'.repeat(1100)}}`,
];
const PAUSES = [null, '"restart"', '"stop"', '"wake"', '0', '""', '{}'];

async function fixture() {
  const h = await startTestCore({ settings: { coordinationReach: 'machine' } }); cores.push(h);
  const owner = await h.connect();
  const { threadId } = await echoThread(h, owner, 'Caller');
  const j = h.core.journal, parent = h.core.threads.require(threadId), mine = parent.projectId!;
  const time = Date.now() - 1e7;
  const projects = [mine, 'other', 'archived', 'removed', 'missing'];
  j.putProject({ id: 'other', name: 'Other', path: `${h.dataDir}/other`, createdAt: time });
  j.putProject({ id: 'archived', name: 'Archived', path: `${h.dataDir}/archived`, createdAt: time, archived: true });
  j.putProject({ id: 'removed', name: 'Removed', path: `${h.dataDir}/removed`, createdAt: time });
  const setting = j.db.query('INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)');
  j.db.transaction(() => {
    for (let i = 1; i <= 900; i++) {
      const id = `thr_${String(i).padStart(6, '0')}`;
      const projectId = i % 50 === 0 ? null : projects[i % projects.length]!;
      // Ties of three at every update time, the cap among them.
      const thread: ThreadSummary = { ...parent, id, projectId, title: `Task ${i}`, branch: i % 9 === 0 ? null : `topic-${i % 7}`, model: i % 4 === 0 ? null : parent.model,
        createdAt: time + i, updatedAt: time + Math.floor(i / 3) * 40, archived: i % 37 === 0, incognito: i % 23 === 0 ? true : undefined,
        teamId: i % 47 === 0 ? 'team' : undefined, councilId: i % 41 === 0 ? 'council' : undefined, status: i % 6 === 0 ? 'running' : 'idle' };
      j.putThread(thread);
      const config = i % 2 === 0 ? CONFIGS[(i / 2) % CONFIGS.length] : null;
      if (config) setting.run(`coordination:${id}`, config);
      const pause = PAUSES[i % PAUSES.length];
      if (pause) setting.run(`coordination-autopause:${id}`, pause);
      if (i % 4 === 0) j.db.query("INSERT INTO turns (id, thread_id, status, queued_at, started_at, finished_at, usage, error) VALUES (?, ?, 'done', ?, ?, ?, null, null)").run(`turn${i}`, id, time, time + 1, time + i);
    }
    j.db.query('UPDATE projects SET removed_at = ? WHERE id = ?').run(time, 'removed');
    j.db.query('INSERT INTO thread_deletions VALUES (?, ?, 0, ?)').run('thr_000013', 'thr_000013', time);
  })();
  return { h, threadId, projects, mine };
}

test('the contact query lists what whole thread rows listed, in order, malformed settings included', async () => {
  const { h, threadId, projects } = await fixture();
  const coordination = h.core.coordination as unknown as { localDirectory: Directory };
  const before = wholeRows(h), after = coordination.localDirectory.bind(coordination);
  for (const projectId of [undefined, ...projects]) {
    const expected = before(projectId);
    expect(JSON.stringify(after(projectId))).toBe(JSON.stringify(expected));
    expect(after(projectId)).toStrictEqual(expected);
  }
  // Both scopes are full, cut among ties, and the lists hold each case the rows were made for.
  expect(after().length).toBe(100);
  expect(after(projects[0]).length).toBe(100);
  const listed = [undefined, ...projects].flatMap(projectId => after(projectId));
  expect(listed.some(c => c.resources === undefined)).toBe(true);
  expect(listed.some(c => c.paused)).toBe(true);
  expect(listed.some(c => !c.paused && h.core.coordination.config(c.threadId).paused)).toBe(true);
  expect(listed.some(c => c.projectArchived)).toBe(true);
  expect(listed.some(c => c.project === undefined)).toBe(true);

  const reads = spyOn(h.core.journal, 'listThreads');
  const settings = spyOn(h.core.journal, 'getSetting');
  try {
    after(); after(projects[0]);
    expect(reads).not.toHaveBeenCalled();
    expect(settings).not.toHaveBeenCalled();
  } finally { reads.mockRestore(); settings.mockRestore(); }

  const grants = spyOn(h.core.contacts.reach, 'granted').mockReturnValue(projects);
  const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
  try {
    const current = { rpc: await agent.call('collaboration.directory', { threadId }), contact: h.core.coordination.contactDirectory('peer') };
    coordination.localDirectory = before;
    expect(await agent.call('collaboration.directory', { threadId })).toStrictEqual(current.rpc);
    expect((h.core.coordination as Coordination).contactDirectory('peer')).toStrictEqual(current.contact);
    expect(current.rpc.agents.length).toBeGreaterThan(100);
  } finally { agent.close(); grants.mockRestore(); }
});
