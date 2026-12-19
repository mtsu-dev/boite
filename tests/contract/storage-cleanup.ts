import { RpcErrorCode, type StorageCleanupReport } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

function wellFormed(report: StorageCleanupReport, applied: boolean): void {
  check(report.applied === applied, `applied: ${report.applied}, expected ${applied}`);
  check(Array.isArray(report.items), 'items is not a list');
  for (const item of report.items) {
    check(item.kind === 'worktree' || item.kind === 'scratch', `kind: ${item.kind}`);
    check(['remove', 'retire', 'keep'].includes(item.action), `action: ${item.action}`);
    check(typeof item.path === 'string' && item.path.length > 0 && typeof item.reason === 'string', `item: ${JSON.stringify(item)}`);
  }
}

export const STORAGE_CLEANUP_SCENARIOS: Record<string, Scenario> = {
  'the storage cleanup lists before it applies, never names a project checkout and refuses an apply that is not a boolean': async (env: ContractEnv) => {
    const folder = await env.newFolder();
    await env.call('projects.add', { path: folder, name: 'cleanup' });
    const listed = await env.call('storage.cleanup', {});
    wellFormed(listed, false);
    check(listed.items.every(item => !item.done), 'a dry run reports something done');
    check(!listed.items.some(item => item.path === folder), 'the project checkout is listed');
    wellFormed(await env.call('storage.cleanup', { apply: false }), false);
    const applied = await env.call('storage.cleanup', { apply: true });
    wellFormed(applied, true);
    check(!applied.items.some(item => item.path === folder), 'the project checkout is cleaned');
    let error: unknown = null;
    try { await env.call('storage.cleanup', { apply: 'yes' as unknown as boolean }); } catch (caught) { error = caught; }
    check(error !== null, 'a non-boolean apply was accepted');
    const { code, data } = failure(error);
    check(code === RpcErrorCode.InvalidParams && data['field'] === 'apply', `expected an invalid apply, got ${code} ${JSON.stringify(data)}`);
  },
};
