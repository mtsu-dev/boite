/**
 * `boite browser passkey`: the agent answers a page's passkey request
 * (`browser/passkey-requests.ts`) with a passkey of the user's vault, lets the
 * site make one, or refuses it. Passkeys come and go in the shape Bitwarden
 * and Vaultwarden keep them (`login.fido2Credentials`), so `bw get item` pipes
 * straight in and what `create` writes goes back into an item. A private key
 * is read from a file or stdin and written only to a new file of mode 0600
 * (on Windows, its folder's access rules), never printed.
 */
import { createPrivateKey } from 'node:crypto';
import { closeSync, openSync, readFileSync, rmSync, writeSync } from 'node:fs';
import { resolve } from 'node:path';
import { browserActionError, BROWSER_PASSKEYS_OFFERED_MAX, type BrowserAction, type BrowserMadePasskey, type BrowserPasskey, type BrowserPasskeyRequest } from '@boite/contracts';
import type { CliIo } from './cli.ts';
import type { CoreClient } from './client.ts';

/** What a vault keeps of a passkey (Bitwarden's `Fido2CredentialView`): binary fields in base64url, the id a GUID or `b64.` and base64url. */
export interface VaultPasskey {
  credentialId: string; keyType: 'public-key'; keyAlgorithm: string; keyCurve: string; keyValue: string;
  rpId: string; rpName?: string; userHandle?: string; userName?: string; userDisplayName?: string;
  counter: string; discoverable: string; creationDate: string;
}

/** The largest file `use` reads: a vault export of a few thousand items. */
const READ_MAX = 16 * 1024 * 1024;
const GUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** A vault's credential id as raw bytes in base64url. */
function credentialBytes(id: string): string {
  if (GUID.test(id)) return Buffer.from(id.replace(/-/g, ''), 'hex').toString('base64url');
  return id.startsWith('b64.') ? id.slice(4) : id;
}

/** Raw bytes as a vault writes the id: a GUID for 16 bytes, as its own passkeys have, `b64.` and base64url otherwise. */
function vaultId(base64url: string): string {
  const bytes = Buffer.from(base64url, 'base64url');
  if (bytes.length !== 16) return `b64.${base64url}`;
  const hex = bytes.toString('hex');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/** Base64 of either alphabet, as base64url without padding. */
const urlSafe = (value: string) => value.replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

/**
 * Every passkey a JSON document holds: a vault item (`bw get item`), a list of
 * them, an export (`items`), a list of `fido2Credentials`, one of them, or
 * what `create` wrote.
 */
export function passkeysIn(document: unknown): BrowserPasskey[] {
  const found: BrowserPasskey[] = [];
  const visit = (value: unknown, depth: number): void => {
    if (depth > 6 || !value || typeof value !== 'object') return;
    if (Array.isArray(value)) { for (const each of value) visit(each, depth + 1); return; }
    const record = value as Record<string, unknown>;
    const passkey = fromRecord(record);
    if (passkey) { found.push(passkey); return; }
    for (const key of ['items', 'login', 'fido2Credentials', 'passkey', 'passkeys']) if (key in record) visit(record[key], depth + 1);
  };
  visit(document, 0);
  return found;
}

function fromRecord(record: Record<string, unknown>): BrowserPasskey | null {
  const text = (key: string) => typeof record[key] === 'string' && record[key] !== '' ? record[key] as string : undefined;
  const id = text('credentialId'), rpId = text('rpId'), key = text('keyValue') ?? text('privateKey');
  if (!id || !rpId || !key) return null;
  const userHandle = text('userHandle');
  const count = Number(record.counter ?? record.signCount ?? 0);
  return {
    credentialId: urlSafe(credentialBytes(id)), rpId, privateKey: urlSafe(key),
    ...(userHandle ? { userHandle: urlSafe(userHandle) } : {}),
    ...(Number.isSafeInteger(count) && count > 0 && count <= 0xffffffff ? { signCount: count } : {}),
  };
}

/** What `create` writes: the vault's own shape, so the agent adds it to an item's `login.fido2Credentials`. */
export function vaultPasskey(made: BrowserMadePasskey, now = new Date()): VaultPasskey {
  // A key Node cannot read is still kept: the site already holds its public half.
  let key: ReturnType<typeof createPrivateKey> | null = null;
  try { key = createPrivateKey({ key: Buffer.from(made.privateKey, 'base64url'), format: 'der', type: 'pkcs8' }); } catch {}
  const curve = key?.asymmetricKeyDetails?.namedCurve;
  return {
    credentialId: vaultId(made.credentialId), keyType: 'public-key',
    keyAlgorithm: !key ? '' : key.asymmetricKeyType === 'ec' ? 'ECDSA' : key.asymmetricKeyType === 'ed25519' ? 'EdDSA' : String(key.asymmetricKeyType).toUpperCase(),
    keyCurve: curve === 'prime256v1' ? 'P-256' : curve ?? '', keyValue: made.privateKey, rpId: made.rpId,
    ...(made.rpName ? { rpName: made.rpName } : {}), ...(made.userHandle ? { userHandle: made.userHandle } : {}),
    ...(made.userName ? { userName: made.userName } : {}), ...(made.userDisplayName ? { userDisplayName: made.userDisplayName } : {}),
    counter: String(made.signCount ?? 0), discoverable: String(made.discoverable), creationDate: now.toISOString(),
  };
}

/** One waiting request, and the commands that answer it. */
export function requestLines(request: BrowserPasskeyRequest, now = Date.now()): string[] {
  const left = Math.max(0, Math.round((request.until - now) / 1000));
  const what = request.kind === 'get'
    ? `sign-in to ${request.rpId} ${request.allowed?.length ? `naming ${request.allowed.length} passkey${request.allowed.length === 1 ? '' : 's'}: ${request.allowed.slice(0, 3).join(', ')}${request.allowed.length > 3 ? ', ...' : ''}` : 'with any of its passkeys'}`
    : `new passkey for ${request.user?.name || 'an account'} at ${request.rpName || request.rpId} (${request.rpId})`;
  const answer = request.kind === 'get' ? `use ${request.id} <vault item json|->` : `create ${request.id} <new file>`;
  return [`${request.id}  ${what}`, `  from ${request.origin} in ${request.tabId}; refused in ${left} s without an answer`,
    `  boite browser passkey ${answer}, or boite browser passkey cancel ${request.id}`];
}

async function waiting(client: CoreClient, threadId: string): Promise<BrowserPasskeyRequest[]> {
  const reply = await client.call('browser.command', { threadId, action: { kind: 'passkey', decision: 'status' } });
  return (reply.value as { requests?: BrowserPasskeyRequest[] } | undefined)?.requests ?? [];
}

/** After an action: the passkey request it led the page to make, which waits for an answer the agent may not expect. */
export async function passkeyNotice(client: CoreClient, threadId: string): Promise<string[]> {
  const requests = await waiting(client, threadId).catch(() => []);
  return requests.flatMap(request => ['  the page asks for a passkey; nobody sees a dialog, so it waits for you:', ...requestLines(request).map(line => `    ${line}`)]);
}

const USAGE = 'browser passkey takes status, use <id> <file|->, create <id> <file> or cancel <id>';

export async function browserPasskey(args: string[], io: CliIo, client: CoreClient, threadId: string): Promise<{ lines: string[]; value: unknown }> {
  const [decision = 'status', requestId, file, extra] = args;
  if (!['status', 'use', 'create', 'cancel'].includes(decision) || extra !== undefined) throw new Error(USAGE);
  if (decision === 'status') {
    if (requestId !== undefined) throw new Error(USAGE);
    const requests = await waiting(client, threadId);
    return { lines: requests.length ? requests.flatMap(request => requestLines(request)) : ['no passkey request waits in this conversation'], value: { requests } };
  }
  if (!requestId) throw new Error(`browser passkey ${decision} needs the request id browser passkey status shows`);
  if (decision === 'cancel' && file !== undefined) throw new Error(USAGE);
  if (decision === 'use' && !file) throw new Error('browser passkey use needs a vault item file, or - for stdin');
  // A private key printed would stay in the agent's transcript: create writes it to a file only.
  if (decision === 'create' && (!file || file === '-')) throw new Error('browser passkey create needs a new file to write the passkey and its private key to');
  const run = async (action: BrowserAction) => {
    const problem = browserActionError(action);
    if (problem) throw new Error(problem);
    return (await client.call('browser.command', { threadId, action })).value as Record<string, unknown>;
  };
  if (decision === 'cancel') {
    await run({ kind: 'passkey', decision, requestId });
    return { lines: [`✓ Refused ${requestId}; the page heard what closing its dialog would say, and may offer another way in`], value: { ok: true, cancelled: true } };
  }
  if (decision === 'use') {
    const request = (await waiting(client, threadId)).find(each => each.id === requestId);
    if (!request) throw new Error(`no passkey request ${requestId} waits in this conversation; boite browser passkey status lists those that do`);
    const text = await readInput(file!, io);
    let document: unknown;
    try { document = JSON.parse(text); } catch { throw new Error(`${file === '-' ? 'stdin' : file} is not JSON: give a vault item (bw get item), an export, or a file browser passkey create wrote`); }
    const all = passkeysIn(document);
    const site = all.filter(passkey => passkey.rpId.toLowerCase() === request.rpId);
    if (!site.length) throw new Error(all.length ? `none of the ${all.length} passkeys in ${file === '-' ? 'stdin' : file} is for ${request.rpId} (they are for ${[...new Set(all.map(passkey => passkey.rpId))].slice(0, 5).join(', ')})` : `${file === '-' ? 'stdin' : file} holds no passkey: a vault item keeps them in login.fido2Credentials`);
    const value = await run({ kind: 'passkey', decision, requestId, passkeys: site.slice(0, BROWSER_PASSKEYS_OFFERED_MAX) });
    return { lines: [`✓ Signed in to ${request.rpId} with passkey ${String(value.credentialId)}`], value };
  }
  const path = resolve(io.cwd, file!);
  // Opened before the site makes the passkey: one whose file cannot be written would lose its private key.
  let fd: number;
  try { fd = openSync(path, 'wx', 0o600); }
  catch (error) { throw new Error(`cannot write a new file at ${path} (${(error as NodeJS.ErrnoException).code ?? String(error)}); passkey request ${requestId} still waits`); }
  let made: VaultPasskey | undefined;
  try {
    const value = await run({ kind: 'passkey', decision: 'create', requestId });
    made = vaultPasskey((value as { passkey: BrowserMadePasskey }).passkey);
    writeSync(fd, `${JSON.stringify(made, null, 2)}\n`);
  } finally {
    closeSync(fd);
    if (!made) rmSync(path, { force: true });
  }
  const { keyValue: _key, ...described } = made;
  return {
    lines: [`✓ The site registered passkey ${made.credentialId} for ${made.userName || 'its account'} at ${made.rpId}`,
      `  saved with its private key to ${path}: add it to the vault item's login.fido2Credentials, then delete the file`],
    value: { ok: true, path, passkey: described },
  };
}

async function readInput(file: string, io: CliIo): Promise<string> {
  if (file !== '-') return readFileSync(resolve(io.cwd, file), 'utf8');
  if (!io.stdin) throw new Error('browser passkey - reads stdin, which this caller does not provide');
  const text = await io.stdin(READ_MAX);
  if (text.length > READ_MAX) throw new Error(`stdin holds more than ${READ_MAX / 1024 / 1024} MB; give the vault item alone`);
  return text;
}
