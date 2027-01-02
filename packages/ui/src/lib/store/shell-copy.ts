import { confirm } from '../confirm.svelte';
import { fromTauri, recordedShellEndpoint, resolveEndpoint, shellEndpointError, type Endpoint } from '../endpoint';
import { keptText } from '../kept-words';
import { desktopShell, mobileApp } from '../shell-platform';
import { fill, strings } from '../strings';
import type { Connection } from './connection.svelte';
import type { StoreContext } from './context';

/** A link names a core this device never met: the user says whether to go there. */
function askToFollowLink(url: string): Promise<boolean> {
  let host = url;
  try {
    host = new URL(url).host;
  } catch {
    /* the raw text, then */
  }
  return confirm.ask({
    title: fill(strings.machines.linkTitle, { host }),
    body: strings.machines.linkBody,
    confirmLabel: strings.machines.linkConfirm,
    cancelLabel: strings.common.cancel,
    danger: true
  });
}

/** Find the startup machine and keep its last saved copy if the shell cannot start its core. */
export async function resolveStartupEndpoint(connection: Connection, ctx: StoreContext, preferLocal: boolean, requested: string | null): Promise<Endpoint | null> {
  const generation = ctx.clientGeneration;
  let drawing: Promise<Endpoint | null> = Promise.resolve(null);
  const endpoint = await resolveEndpoint(preferLocal, askToFollowLink, async () => {
    let live = false;
    // Draw the copy before the start answers or after it failed, never over a core that answered.
    drawing = recordedShellEndpoint().then(async recorded => {
      if (!recorded || live || generation !== ctx.clientGeneration) return null;
      connection.endpointUrl = recorded.url;
      connection.localCore = true;
      await connection.startup.previewLocal(recorded, requested);
      return recorded;
    }).catch(() => null);
    const found = await fromTauri();
    live = found !== null;
    return found;
  });
  if (endpoint || generation !== ctx.clientGeneration) return endpoint;
  const drawn = await drawing;
  if (generation !== ctx.clientGeneration) return null;
  keepCopy(connection, ctx, drawn, requested);
  if (mobileApp()) connection.pairingRequired = true;
  return null;
}

/**
 * The shell's own core did not start, and its last address drew a saved copy: the copy stays read-only behind a client
 * that is never opened by itself. Reconnect asks the shell for its core first (`Connection.connect`). With no copy,
 * nothing of that address is kept. The shell's reason, when it has one, is the store's error: the core exited and
 * what it printed, or a start that never answered.
 */
function keepCopy(connection: Connection, ctx: StoreContext, drawn: Endpoint | null, requested: string | null): void {
  if (drawn && connection.startup.identity) connection.attachEndpoint(drawn, true, requested);
  else connection.startup.stop();
  connection.connection = 'closed';
  const refusal = desktopShell() ? shellEndpointError() : null;
  if (refusal) ctx.store.error = fill(strings.errors.coreStart, { reason: keptText(refusal) });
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
