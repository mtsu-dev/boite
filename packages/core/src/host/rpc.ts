import type { Core } from '../core.ts';

/**
 * Host access methods. access.ts decides who reaches each: the owner all of
 * them, a paired device `host.answer`, `host.status`, `host.list` and
 * `host.close`, an agent `host.request`, `host.status` and `host.close` on its
 * own thread, and a plugin none.
 */
export function registerHostMethods(core: Core): void {
  core.router.register('host.request', p => core.host.request(p));
  core.router.register('host.status', p => ({ access: core.host.status(p.threadId) }));
  core.router.register('host.list', () => ({ access: core.host.list() }));
  core.router.register('host.answer', (p, ctx) => core.host.answer(p, ctx.connection.identity.principal));
  core.router.register('host.close', (p, ctx) => core.host.close(p, ctx.connection.identity.principal));
}
