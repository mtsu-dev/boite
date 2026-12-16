/**
 * Passkeys in the core's own browser. Headless Chrome cannot draw the dialog
 * of a WebAuthn request, so `navigator.credentials.get` and `create` waited
 * there until the page's own timeout (minutes on Microsoft's sign-in) with
 * nothing the agent or the person in the panel could answer or cancel, and
 * the page never offered its password instead.
 *
 * Each tab gets Chrome's virtual authenticator environment instead, with one
 * authenticator per transport a site can name. None holds a credential and
 * each fails its user verification: a sign-in finds no credential, and Chrome
 * asks an authenticator that verifies its user to do so before it makes one,
 * so a registration fails too, even with `userVerification: 'discouraged'`.
 * Every call settles at once with `NotAllowedError`, the answer of a person
 * who cancelled, and no site is ever given a credential of a key that does
 * not exist (measured on 2026-12-16 with Chrome for Testing 157 on Linux,
 * `browser-passkeys.test.ts`). Chrome has no virtual authenticator for
 * `smart-card`: a credential a site lists for that transport alone still waits.
 * With an authenticator of this computer, the page's
 * `isUserVerifyingPlatformAuthenticatorAvailable()` answers true.
 *
 * Chrome ends the environment of a page when any session of that page
 * detaches, not only the one that enabled it: the session that held a new
 * page (`popups.ts`) and a viewer's stream both do. The tab's own session sets
 * it again each time.
 */
import type { DiagnosticLogs } from '../logs.ts';
import { CdpSessionDetachedError } from './cdp.ts';
import type { Tab } from './types.ts';

/** The transports of Chrome's virtual authenticators; `cable` answers a site that names `hybrid`. */
const TRANSPORTS = ['internal', 'usb', 'nfc', 'ble', 'cable'] as const;

const refusing = (transport: string) => ({
  protocol: 'ctap2', transport,
  hasResidentKey: true, hasUserVerification: true, isUserVerified: false, automaticPresenceSimulation: true,
});

/**
 * From before the tab's page runs to the end of its session, each WebAuthn
 * request of the page and of its frames is refused at once. It settles once
 * the first setting holds; a setting Chrome refused is logged, never the end
 * of the tab's own session. The desktop app's webviews keep their own WebAuthn.
 */
export function refusePasskeys(tab: Pick<Tab, 'engine' | 'targetId' | 'sessionId' | 'threadId' | 'off'>, logs: Pick<DiagnosticLogs, 'record'>): Promise<void> {
  const { engine: { cdp }, targetId, sessionId } = tab;
  let ended = false;
  let queue = Promise.resolve();
  const set = () => queue = queue.then(async () => {
    if (ended) return;
    await cdp.send('WebAuthn.enable', { enableUI: false }, sessionId);
    await Promise.all(TRANSPORTS.map(transport => cdp.send('WebAuthn.addVirtualAuthenticator', { options: refusing(transport) }, sessionId)));
  }).catch((error: unknown) => {
    if (ended || error instanceof CdpSessionDetachedError) return;
    logs.record('warn', `A browser tab could not refuse passkey requests, which then wait until the page gives up: ${error instanceof Error ? error.message : String(error)}`,
      { source: 'browser', event: 'browser.passkeys-unrefused', threadId: tab.threadId });
  });
  const stop = tab.engine.cdp.on('Target.detachedFromTarget', params => {
    if (params.sessionId === sessionId) { ended = true; stop(); }
    else if (params.targetId === targetId) void set();
  });
  tab.off.push(() => { ended = true; stop(); });
  return set();
}
