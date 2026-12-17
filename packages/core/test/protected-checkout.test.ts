import { expect, spyOn, test } from 'bun:test';
import * as fs from 'node:fs';
import * as promises from 'node:fs/promises';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { captureExecutionPolicy } from '../src/execution-policy.ts';
import { ProtectedCheckout } from '../src/platform/protected-checkout.ts';
import { thrown } from './settle.ts';

test.each([false, true])('a busy scratch directory is retried after revocation and reports a persistent lock (locked: %s)', async locked => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'boite-private-exit-')));
  const checkout = join(root, 'project');
  mkdirSync(checkout);
  const view = new ProtectedCheckout(captureExecutionPolicy({
    scope: { kind: 'job', id: 'exit', associationId: 'fixture', grantRevision: 1 },
    checkout, credentialPaths: [], expiresAt: Date.now() + 60_000,
  }), root);
  const remove = fs.rmSync;
  const retry = promises.rm;
  const lock = spyOn(promises, 'rm').mockImplementation(async (path, options) => {
    if (locked && path === view.scratch) throw Object.assign(new Error('still locked'), { code: 'EBUSY' });
    await retry(path, options);
  });
  const busy = spyOn(fs, 'rmSync').mockImplementation((path, options) => {
    if (path === view.scratch) throw Object.assign(new Error('directory still held'), { code: 'EBUSY' });
    remove(path, options);
  });
  try {
    const closing = view.closeAfterExit();
    expect(() => view.flush()).toThrow('private view is closed');
    if (locked) expect(await thrown(closing)).toThrow('directory still held');
    else await closing;
    expect(lock.mock.calls.filter(([path]) => path === view.scratch)).toHaveLength(locked ? 20 : 1);
    expect(existsSync(view.scratch)).toBe(locked);
  } finally { busy.mockRestore(); lock.mockRestore(); rmSync(root, { recursive: true, force: true }); }
});

test('a temporary directory alias produces a canonical private checkout without exposing secrets', () => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'boite-private-alias-')));
  let view: ProtectedCheckout | undefined;
  try {
    const checkout = join(root, 'project'), temporary = join(root, 'temporary'), alias = join(root, 'alias');
    mkdirSync(checkout); mkdirSync(temporary);
    symlinkSync(temporary, alias, 'junction');
    writeFileSync(join(checkout, 'ordinary.txt'), 'original');
    writeFileSync(join(checkout, '.env'), 'SYNTHETIC_SECRET');
    const policy = captureExecutionPolicy({
      scope: { kind: 'job', id: 'alias', associationId: 'fixture', grantRevision: 1 },
      checkout, credentialPaths: [], expiresAt: Date.now() + 60_000,
    });
    view = new ProtectedCheckout(policy, alias);
    expect(view.scratch).toBe(realpathSync(view.scratch));
    expect(view.root).toBe(realpathSync(view.root));
    expect(existsSync(join(view.root, '.env'))).toBe(false);
    writeFileSync(join(view.root, 'ordinary.txt'), 'changed');
    expect(view.flush()).toEqual(['ordinary.txt']);
    expect(readFileSync(join(checkout, 'ordinary.txt'), 'utf8')).toBe('changed');
    expect(readFileSync(join(checkout, '.env'), 'utf8')).toBe('SYNTHETIC_SECRET');
  } finally {
    view?.close();
    rmSync(root, { recursive: true, force: true });
  }
});


test('publication refuses a deletion when another host file was edited during the write phase', () => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'boite-delete-conflict-')));
  let view: ProtectedCheckout | undefined;
  const truncate = fs.ftruncateSync;
  let hook: ReturnType<typeof spyOn> | undefined;
  try {
    const checkout = join(root, 'project'); mkdirSync(checkout);
    writeFileSync(join(checkout, 'changed.txt'), 'before'); writeFileSync(join(checkout, 'deleted.txt'), 'before');
    const policy = captureExecutionPolicy({scope: {kind: 'job', id: 'delete', associationId: 'fixture', grantRevision: 1}, checkout, credentialPaths: [], expiresAt: Date.now() + 60000});
    view = new ProtectedCheckout(policy);
    writeFileSync(join(view.root, 'changed.txt'), 'agent edit'); fs.unlinkSync(join(view.root, 'deleted.txt'));
    hook = spyOn(fs, 'ftruncateSync').mockImplementation((fd, size) => {
      truncate(fd, size); writeFileSync(join(checkout, 'deleted.txt'), 'new host work');
    });
    expect(() => view!.flush()).toThrow('host file changed since capture');
    expect(readFileSync(join(checkout, 'deleted.txt'), 'utf8')).toBe('new host work');
  } finally {hook?.mockRestore(); view?.close(); rmSync(root, {recursive: true, force: true});}
});
