/**
 * The authenticators of the core's own browser. Headless Chrome cannot draw
 * the dialog of a WebAuthn request, so `navigator.credentials.get` and
 * `create` waited there until the page's own timeout (minutes on Microsoft's
 * sign-in) with nothing the agent or the person in the panel could answer or
 * cancel, and the page never offered its password instead. The requests of a
 * tab's top frame now wait for an answer (`passkey-requests.ts`); every other
 * request, and those answers between their turns, meet these authenticators.
 *
 * Each tab gets Chrome's virtual authenticator environment, with one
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
import type { BrowserPasskey } from '@boite/contracts';
import { refused } from '../errors.ts';
import type { Cdp } from './cdp.ts';

/** The transports of Chrome's virtual authenticators; `cable` answers a site that names `hybrid`. */
const TRANSPORTS = ['internal', 'usb', 'nfc', 'ble', 'cable'] as const;

/** Each call of a setting, which Chrome answers in milliseconds: a tab waits for it before its page goes on. */
export const PASSKEY_SET_MS = 5000;

/** Chrome's answer to a second authenticator of this computer in one environment. */
const ONE_INTERNAL = /only supports one internal authenticator/;

const authenticator = (transport: string, verifies: boolean) => ({
  protocol: 'ctap2', transport,
  hasResidentKey: true, hasUserVerification: true, isUserVerified: verifies, automaticPresenceSimulation: true,
});

/**
 * Sets the environment on one session of a page without waiting between
 * commands: Chrome applies a session's commands in the order they arrive, so
 * a request the page makes after them is refused.
 */
export function refusePasskeysOn(cdp: Pick<Cdp, 'send'>, sessionId: string): Promise<unknown> {
  return Promise.all([cdp.send('WebAuthn.enable', { enableUI: false }, sessionId, PASSKEY_SET_MS),
    ...TRANSPORTS.map(transport => cdp.send('WebAuthn.addVirtualAuthenticator', { options: authenticator(transport, false) }, sessionId, PASSKEY_SET_MS)
      // The session that held a window set the page's environment first, and Chrome keeps one authenticator of this computer per environment.
      .catch((error: unknown) => { if (transport !== 'internal' || !ONE_INTERNAL.test(String(error))) throw error; }))]);
}

/** The page's own authenticators are taken away first: Chrome would let a refusing one answer. */
async function emptied(cdp: Pick<Cdp, 'send'>, sessionId: string): Promise<void> {
  await cdp.send('WebAuthn.disable', {}, sessionId, PASSKEY_SET_MS);
  await cdp.send('WebAuthn.enable', { enableUI: false }, sessionId, PASSKEY_SET_MS);
}

/** CDP gives binary fields in base64, the CLI in base64url. */
const standard = (url: string) => Buffer.from(url, 'base64url').toString('base64');
const urlSafe = (base64: string) => Buffer.from(base64, 'base64').toString('base64url');

/**
 * Gives the page one authenticator per transport, each verifying its user and
 * holding `passkeys`, and answers their ids: the page's next request signs in
 * with one of them, or makes a passkey on one when none is given. Each holds
 * them all, since Chrome asks only the authenticators of the transports a
 * sign-in names (one authenticator of this computer kept a sign-in naming a
 * security key waiting, 2026-12-18).
 */
export async function lendPasskeys(cdp: Pick<Cdp, 'send'>, sessionId: string, passkeys: BrowserPasskey[]): Promise<string[]> {
  await emptied(cdp, sessionId);
  const ids = await Promise.all(TRANSPORTS.map(transport => cdp.send<{ authenticatorId: string }>('WebAuthn.addVirtualAuthenticator', { options: authenticator(transport, true) }, sessionId, PASSKEY_SET_MS)
    // A window's page keeps the one of this computer the session that held it set (`popups.ts`).
    .then(reply => reply.authenticatorId, (error: unknown) => { if (transport === 'internal' && ONE_INTERNAL.test(String(error))) return null; throw error; })))
    .then(all => all.filter(id => id !== null));
  await Promise.all(ids.flatMap(authenticatorId => passkeys.map(passkey => cdp.send('WebAuthn.addCredential', {
    authenticatorId,
    credential: {
      credentialId: standard(passkey.credentialId), rpId: passkey.rpId, privateKey: standard(passkey.privateKey), signCount: passkey.signCount ?? 0,
      isResidentCredential: passkey.userHandle !== undefined, ...(passkey.userHandle !== undefined ? { userHandle: standard(passkey.userHandle) } : {}),
    },
  }, sessionId, PASSKEY_SET_MS).catch((error: unknown) => {
    // Chrome names the field it refused, never the key.
    throw refused(`the browser refused passkey ${passkey.credentialId}: ${error instanceof Error ? error.message : String(error)}`);
  }))));
  return ids;
}

/** The passkey the page's registration made on one of `authenticators`, with its private key. */
export async function madePasskey(cdp: Pick<Cdp, 'send'>, sessionId: string, authenticators: string[], credentialId: string, rpId: string): Promise<BrowserPasskey & { discoverable: boolean }> {
  for (const authenticatorId of authenticators) {
    const { credentials } = await cdp.send<{ credentials: Array<{ credentialId: string; privateKey: string; rpId?: string; userHandle?: string; signCount: number; isResidentCredential: boolean }> }>(
      'WebAuthn.getCredentials', { authenticatorId }, sessionId, PASSKEY_SET_MS);
    const made = credentials.find(credential => urlSafe(credential.credentialId) === credentialId);
    if (made) {
      return {
        credentialId, rpId: made.rpId ?? rpId, privateKey: urlSafe(made.privateKey), signCount: made.signCount, discoverable: made.isResidentCredential,
        ...(made.userHandle ? { userHandle: urlSafe(made.userHandle) } : {}),
      };
    }
  }
  throw refused(`the site registered passkey ${credentialId}, but the browser did not hand its key over: remove it from the account, or sign in another way`);
}

/** After an answer: the authenticators it lent go, and those that refuse come back. */
export async function restorePasskeyRefusal(cdp: Pick<Cdp, 'send'>, sessionId: string): Promise<void> {
  await cdp.send('WebAuthn.disable', {}, sessionId, PASSKEY_SET_MS);
  await refusePasskeysOn(cdp, sessionId);
}
