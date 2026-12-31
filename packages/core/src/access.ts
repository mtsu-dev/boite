/*
 * Who may call what.
 *
 * The owner is the process holding the core token: the shell, the dev client,
 * anything that can read `core.json`. A paired device holds a session token it
 * got through a pairing link, and it is a guest: it reads the threads and their
 * working trees (never writing a file, except appending its own review pins to
 * `.boite/designs/<slug>/design.json` via `design.annotate`, without editing or
 * removing existing pins), answers what an agent asks and sends prompts. The
 * one route it changes on its own is the owner's saved subscription gateway,
 * which it may turn on or off and never reconfigure. It may also apply a
 * change a mochi's setting card proposes, as proposed.
 *
 * An agent holds the per-thread token the core put in the environment of a
 * process its thread launched. It is the narrowest of the three: it reaches
 * `AGENT_METHODS` and only ever on its own thread. That holds for an agent
 * that goes through `boite`; its shell runs as the owner's user and can read
 * `core.json`, whose token is the owner's, unless its own sandbox or the
 * permission mode keeps it from the data directory. The lists below bound a
 * confused agent, not one written to get out, as for plugins.
 *
 * The device and agent lists live in `packages/contracts/src/access.ts`, with
 * the decision below them, so the in-memory client refuses what the core
 * refuses. Together they are
 * the whole boundary: read them when asking what a stolen phone, or an agent
 * that went off, is worth. A method that is in neither is the owner's: a new
 * method added tomorrow is refused to both until someone decides otherwise,
 * on purpose.
 * core.logs stays owner-only: diagnostic causes can describe other threads,
 * local paths and account failures even after credential redaction. Agents
 * read the anonymized diagnostics.* view instead, which the owner can turn off.
 * resources.usage permits paired reads of sanitized metrics; process traces,
 * resource settings and tree termination remain owner-only.
 * speech.streamStart/Chunk/Finish permit phone dictation only through the
 * owner's configured engine; sessions and cancellation belong to one connection.
 * threads.archive lets a paired phone mark an idle conversation done under the
 * owner's retention policy. threads.remove and threads.restore reach paired
 * devices and plugins too, since a removal is recoverable for the retention
 * period; purging and the retention policy stay owner-only. Restoring an
 * archive cancels its expiry before recoverable cleanup.
 * quotas.list and subscriptionProxy.quotas let a phone draw the same limit bars
 * as the owner without a dashboard embed; a forced refresh reaches the
 * providers and stays the owner's, as do monitoring switches and resets.
 * quotas.alert lets a phone choose when a window it already reads notifies;
 * the alert check reads only the accounts that have an alert, every five
 * minutes, the cadence the core keeps whoever set it.
 * subscriptionProxy.setEnabled lets a phone turn the owner's configured gateway
 * on or off; its kind, URLs and key stay owner-only (subscriptionProxy.configure).
 * agents.settings.apply lets any paired device, a script's included, apply an
 * open mochi setting card exactly as drawn. It names no value of its own, but
 * a device that prompts a thread can have its agent draw the card it applies:
 * what a card may change (agent-setting-requests.ts) is within its reach.
 * push.kinds lets a paired device choose which kinds of notification its own
 * subscription receives; it reaches no other device's destination.
 * secrets.answer and secrets.protect accept values only where
 * `Connection.carries`: loopback, Tailscale, HTTPS terminated on this machine,
 * or plain HTTP inside a private network, which the card says. Plain HTTP from
 * elsewhere is refused with the reason, so a key never leaves the network in clear.
 * policy.get lets a paired device draw the controls the admin policy locks,
 * as the desktop does. It holds no secret, only what the file says and where
 * it lies; no RPC changes it, only an administrator editing the file.
 * announcements.list and announcements.markRead reach paired devices: the
 * text comes from public news and installed release notes. A phone can clear
 * its unread dot and undo hiding a note. Only read marks change. The fetch
 * itself follows the core's admin policy whoever asks.
 */

import { accessRefusal, mayHearEvent, PLUGIN_SELF_EVENTS, type RpcEventName, type RpcMethodName } from '@boite/contracts';
import { refused } from './errors.ts';
import type { Connection } from './router.ts';


/** Whether the connection hears the event; a plugin hears its own settings change, never another plugin's. */
export function mayReceiveEvent(name: RpcEventName, connection: Connection, payload?: unknown): boolean {
  const { principal, permissions, pluginId } = connection.identity;
  if (!mayHearEvent(name, principal, permissions)) return false;
  return !(principal === 'plugin' && PLUGIN_SELF_EVENTS.has(name) && (payload as { id?: unknown } | null | undefined)?.id !== pluginId);
}

/** Throws unless the connection may call the method, naming the method. */
export function assertAllowed(method: RpcMethodName, connection: Connection, params?: unknown): void {
  const refusal = accessRefusal(method, connection.identity, params);
  if (refusal) throw refused(refusal.message, refusal.data);
}
