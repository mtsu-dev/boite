import { shellEndpointError, type Endpoint } from '../endpoint';
import { desktopShell } from '../shell-platform';
import { fill, strings } from '../strings';
import type { Connection } from './connection.svelte';
import type { StoreContext } from './context';

/**
 * The shell's own core did not start, and its last address drew a saved copy: the copy stays read-only behind a client
 * that is never opened by itself. Reconnect asks the shell for its core first (`Connection.connect`). With no copy,
 * nothing of that address is kept. The shell's reason, when it has one, is the store's error: the core exited and
 * what it printed, or a start that never answered.
 */
export function keepCopy(connection: Connection, ctx: StoreContext, drawn: Endpoint | null, requested: string | null): void {
  if (drawn && connection.startup.identity) connection.attachEndpoint(drawn, true, requested);
  else connection.startup.stop();
  connection.connection = 'closed';
  const refusal = desktopShell() ? shellEndpointError() : null;
  if (refusal) ctx.store.error = fill(strings.errors.coreStart, { reason: refusal });
}

/**
 * The same for the shell's own core beside the machine this window opened on: the copy its recorded address draws,
 * kept as above. Whether a copy shows.
 */
export async function drawShellCopy(connection: Connection, ctx: StoreContext, recorded: Endpoint): Promise<boolean> {
  const generation = ctx.clientGeneration;
  connection.endpointUrl = recorded.url;
  connection.localCore = true;
  await connection.startup.previewLocal(recorded, null);
  if (generation !== ctx.clientGeneration) return false;
  keepCopy(connection, ctx, recorded, null);
  return connection.startup.identity !== null;
}
