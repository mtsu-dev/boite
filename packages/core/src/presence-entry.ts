/**
 * The one way to the rich presence's code in the core (`presence/`),
 * required when the methods are registered rather than at the top of
 * `modules.ts`, so its sockets' code loads with the method table only.
 */
import type { Core } from './core.ts';

export function registerPresenceMethods(core: Core): void {
  // The socket that set the presence clears it as it closes, the core's shutdown included.
  (require('./presence/rpc.ts') as typeof import('./presence/rpc.ts')).registerPresence(core);
}
