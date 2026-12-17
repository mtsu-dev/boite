/**
 * The `secrets.*` methods. Agents ask, use, list and revoke for their own thread
 * (`AGENT_METHODS`); answering with a value from a paired device needs a link
 * nobody reads on the way (`Connection.encrypted`).
 */
import { secretScopeError } from '@boite/contracts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';

export function registerSecretMethods(core: Core): void {
  core.router.register('secrets.protect', (params, ctx) => {
    const error = secretScopeError(params);
    if (error) throw refused(`secrets.protect: ${error.field} expected ${error.expected}`, error);
    return core.secrets.protect(params, ctx.connection.encrypted === true);
  });
  core.router.register('secrets.pending', (params) => {
    if ('threadId' in params) {
      if (typeof params.threadId !== 'string') throw refused('secrets.pending: threadId must be a string', { field: 'threadId', expected: 'a thread id' });
      core.threads.require(params.threadId);
    }
    return core.secrets.pending(params.threadId);
  });
  core.router.register('secrets.ask', (params, ctx) => core.secrets.ask(params, ctx.connection));
  core.router.register('secrets.answer', (params, ctx) => core.secrets.answer(params, ctx.connection.encrypted === true));
  core.router.register('secrets.use', (params, ctx) => core.secrets.use(params, ctx.connection, ctx.signal));
  core.router.register('secrets.held', (params) => {
    if (params.threadId !== undefined) {
      if (typeof params.threadId !== 'string') throw refused('secrets.held: threadId must be a string', { field: 'threadId', expected: 'a thread id' });
      core.threads.require(params.threadId);
    }
    return { held: core.secrets.held(params.threadId) };
  });
  core.router.register('secrets.revoke', (params) => {
    if (typeof params.threadId !== 'string') throw refused('secrets.revoke: threadId must be a string', { field: 'threadId', expected: 'a thread id' });
    return core.secrets.revoke(params.threadId, params.ref);
  });
  core.router.register('secrets.list', async (params, ctx) => {
    const error = secretScopeError(params);
    if (error) throw refused(`secrets.list: ${error.field} expected ${error.expected}`, error);
    const projectId = 'threadId' in params ? core.threads.require(params.threadId).projectId : core.projects.require(params.projectId).id;
    return { ...(await core.secrets.list(projectId)), encrypted: ctx.connection.encrypted === true, protectPaste: true };
  });
}
