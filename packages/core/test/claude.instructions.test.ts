import { describe, expect, test } from 'bun:test';
import { mkdirSync, realpathSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { duplicateInstructions } from '../src/drivers/claude/instructions.ts';
import { waitFor } from './harness.ts';
import { calls, claudeThread, harness, init, scripted, useClaudeHarness } from './fixtures/claude-query.ts';

useClaudeHarness();

function git(cwd: string, ...args: string[]): void {
  const run = Bun.spawnSync({ cmd: ['git', ...args], cwd, stdout: 'pipe', stderr: 'pipe', windowsHide: true, env: {
    ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid',
  } });
  if (!run.success) throw new Error(`git ${args.join(' ')} failed: ${run.stderr.toString()}`);
}

/** A project with tracked instructions and a rule, and a private note git never sees. */
function project(): string {
  const root = realpathSync(harness.dataDir);
  const path = join(root, 'instructed');
  mkdirSync(join(path, '.claude', 'rules', 'a', 'b', 'c', 'd', 'e'), { recursive: true });
  writeFileSync(join(path, 'AGENTS.md'), 'project rules\n');
  writeFileSync(join(path, '.claude', 'rules', 'ui.md'), 'ui rules\n');
  writeFileSync(join(path, '.claude', 'rules', 'a', 'b', 'c', 'd', 'e', 'deep.md'), 'deep rules\n');
  writeFileSync(join(path, '.gitignore'), 'CLAUDE.local.md\n.boite/\n');
  git(path, 'init', '-q');
  git(path, 'add', '.');
  git(path, 'commit', '-q', '-m', 'init');
  writeFileSync(join(path, 'CLAUDE.local.md'), 'private notes\n');
  return path;
}

describe('claude instruction files', () => {
  test('a worktree thread inside its project excludes the project root copies it also has', async () => {
    const client = await harness.connect();
    const path = project();
    const threadId = await claudeThread(client);
    const { accountId } = harness.core.threads.require(threadId);
    const added = await client.call('projects.add', { path, name: 'instructed' });
    const thread = await client.call('threads.create', { projectId: added.id, accountId, providerId: 'claude', worktree: {} });
    expect(thread.cwd.startsWith(join(path, '.boite', 'worktrees'))).toBe(true);
    await client.call('threads.update', { threadId: thread.id, title: 'worktree' });
    scripted(fake => fake.emit(init('sess-worktree')));
    await client.call('threads.focus', { threadId: thread.id });
    await waitFor(() => calls.length === 1);
    // The untracked note exists only at the project root: Claude still reads it from there.
    expect(calls[0]!.options.settings).toMatchObject({
      claudeMdExcludes: [join(path, 'AGENTS.md'), join(path, '.claude', 'rules', 'a', 'b', 'c', 'd', 'e', 'deep.md'), join(path, '.claude', 'rules', 'ui.md')],
    });
  });

  test('the main checkout is found from the worktree file when the sandbox moves the common dir', () => {
    const path = project();
    const worktree = join(path, '.boite', 'worktrees', 'wt-sandboxed');
    git(path, 'worktree', 'add', '-q', worktree, '-b', 'sandboxed');
    // What BoiteOS does: the thread's git reads a common dir of its own, so the
    // CLI no longer sees `<project>/.git` and loads both copies.
    writeFileSync(join(path, '.git', 'worktrees', 'wt-sandboxed', 'commondir'), `${join(harness.dataDir, 'private-git')}\n`);
    const expected = [join(path, 'AGENTS.md'), join(path, '.claude', 'rules', 'a', 'b', 'c', 'd', 'e', 'deep.md'), join(path, '.claude', 'rules', 'ui.md')];
    expect(duplicateInstructions(worktree)).toEqual(expected);
    mkdirSync(join(worktree, 'src'));
    expect(duplicateInstructions(join(worktree, 'src'))).toEqual(expected);
    expect(duplicateInstructions(path)).toEqual([]);
  });

  test('a worktree outside its project has nothing above it to exclude', () => {
    const path = project();
    const outside = join(realpathSync(harness.dataDir), 'shared', 'instructed-wt');
    git(path, 'worktree', 'add', '-q', outside, '-b', 'outside');
    expect(duplicateInstructions(outside)).toEqual([]);
  });
});
