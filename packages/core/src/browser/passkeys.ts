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
 * detaches, not only the one that enabled it, and a request made before the
 * next setting waits as before (15 detaches in 200 with a request every
 * 2 ms, measured the same day). The session that held a new window
 * (`popups.ts`) sets it before the window's page runs and stays until the
 * window closes; a viewer's stream detaches when it ends, and the tab's
 * own session then sets it again. Headless Chrome cuts the WebAuthn
 * connection of some new windows, and each request of that page then fails
 * at once with `NotSupportedError` ("Error connecting to Web Authentication
 * service"): 6 windows in 60 without any environment, whose 53 others waited,
 * and 10 in 80 with it (raw CDP, 2026-12-17). Waiting for the setting's
 * answers before the window runs did not prevent it.
 */
import type { DiagnosticLogs } from '../logs.ts';
import { type Cdp, CdpSessionDetachedError } from './cdp.ts';
import type { Tab } from './types.ts';

/** The transports of Chrome's virtual authenticators; `cable` answers a site that names `hybrid`. */
const TRANSPORTS = ['internal', 'usb', 'nfc', 'ble', 'cable'] as const;

/** Each call of a setting, which Chrome answers in milliseconds: a tab waits for it before its page goes on. */
const SET_MS = 5000;

/** Chrome's answer to a second authenticator of this computer in one environment. */
const ONE_INTERNAL = /only supports one internal authenticator/;

const refusing = (transport: string) => ({
  protocol: 'ctap2', transport,
  hasResidentKey: true, hasUserVerification: true, isUserVerified: false, automaticPresenceSimulation: true,
});

/**
 * Sets the environment on one session of a page without waiting between
 * commands: Chrome applies a session's commands in the order they arrive, so
 * a request the page makes after them is refused.
 */
export function refusePasskeysOn(cdp: Pick<Cdp, 'send'>, sessionId: string): Promise<unknown> {
  return Promise.all([cdp.send('WebAuthn.enable', { enableUI: false }, sessionId, SET_MS),
    ...TRANSPORTS.map(transport => cdp.send('WebAuthn.addVirtualAuthenticator', { options: refusing(transport) }, sessionId, SET_MS)
      // The session that held a window set the page's environment first, and Chrome keeps one authenticator of this computer per environment.
      .catch((error: unknown) => { if (transport !== 'internal' || !ONE_INTERNAL.test(String(error))) throw error; }))]);
}

/**
 * From before the tab's first address to the end of its session, each WebAuthn
 * request of the page and of its frames is refused at once. It settles once
 * the setting holds; a setting Chrome refused is logged unless another follows,
 * never the end of the tab's own session. The desktop app's webviews keep their own WebAuthn.
 */
export function refusePasskeys(tab: Pick<Tab, 'engine' | 'targetId' | 'sessionId' | 'threadId' | 'off'>, logs: Pick<DiagnosticLogs, 'record'>): Promise<void> {
  const { engine: { cdp }, targetId, sessionId } = tab;
  let ended = false;
  let waiting = 0;
  let queue = Promise.resolve();
  const set = () => {
    waiting++;
    queue = queue.then(() => {
      waiting--;
      return ended ? undefined : refusePasskeysOn(cdp, sessionId);
    }).then(() => {}, (error: unknown) => {
      // A session that detached between two commands ended what the first set: the next setting does it again.
      if (ended || waiting || error instanceof CdpSessionDetachedError) return;
      logs.record('warn', `A browser tab could not refuse passkey requests, which then wait until the page gives up: ${error instanceof Error ? error.message : String(error)}`,
        { source: 'browser', event: 'browser.passkeys-unrefused', threadId: tab.threadId });
    });
  };
  const stop = cdp.on('Target.detachedFromTarget', params => {
    if (params.sessionId === sessionId) { ended = true; stop(); }
    else if (params.targetId === targetId) set();
  });
  tab.off.push(() => { ended = true; stop(); });
  // A session that detached during the first setting queued another: the tab goes on once the last one holds.
  const settled = async (): Promise<void> => { const last = queue; await last; if (last !== queue) return settled(); };
  set();
  return settled();
}
