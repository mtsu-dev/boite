/**
 * What an agent does with a secret it holds by ref: the core writes it into
 * an ignored env file, or hands it to a command in an env var or on stdin,
 * and gives back only the masked output.
 */
import { closeSync, constants, existsSync, fchmodSync, fstatSync, ftruncateSync, lstatSync, openSync, readFileSync, realpathSync, statSync, writeSync } from 'node:fs';
import { dirname, isAbsolute, relative, resolve, sep } from 'node:path';
import type { SecretExecUse, SecretUseResult, SecretWriteUse, ThreadId } from '@boite/contracts';
import { RpcErrorCode } from '@boite/contracts';
import type { Core } from '../core.ts';
import { RpcFailure, refused } from '../errors.ts';
import { git } from '../git/read.ts';
import type { Connection } from '../router.ts';

const SECRET_OUTPUT_BYTES = 1024 * 1024;
const RUN_TIMEOUT_MS = 10 * 60_000;
const RUN_MAX_TIMEOUT_MS = 60 * 60_000;
const VARIABLE = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;
const encoder = new TextEncoder();

export class SecretLauncherVersionRefusal extends RpcFailure {
  constructor(component: 'os' | 'osd', diagnostic: string) {
    super(RpcErrorCode.Refused, `BoiteOS version mismatch: update ${component} and retry with the same ref (${diagnostic.trim()})`);
  }
}

/**
 * Set by a use at the moment the value leaves the core: the write starts, the
 * command is spawned with it, or stdin gets it. A refusal before then leaves a
 * single-use ref unspent.
 */
export interface SecretDelivery { delivered: boolean }

function inside(root: string, path: string): boolean {
  const rel = relative(root, path);
  return rel !== '' && !isAbsolute(rel) && !rel.split(sep).includes('..');
}

/** The real path of `file` under the thread's folder, symlinks resolved, or a refusal naming the field. */
function containedPath(cwd: string, file: string): { root: string; path: string } {
  if (typeof file !== 'string' || file.trim().length === 0) throw refused('path: expected a file inside the conversation\'s folder', { field: 'path', expected: cwd });
  let root: string;
  try { root = realpathSync(cwd); } catch { throw refused(`path: the conversation's folder ${cwd} does not exist`, { field: 'path', expected: cwd }); }
  const wanted = resolve(cwd, file);
  let parent: string;
  try { parent = realpathSync(dirname(wanted)); } catch { throw refused(`path: the folder of ${file} does not exist`, { field: 'path', expected: `an existing folder inside ${root}` }); }
  let path = resolve(parent, wanted.slice(dirname(wanted).length + 1));
  if (existsSync(path)) {
    path = realpathSync(path);
    if (!statSync(path).isFile()) throw refused(`path: ${file} is not a file`, { field: 'path', expected: 'a file' });
  } else if (lstatSync(path, { throwIfNoEntry: false })?.isSymbolicLink()) {
    // A dangling link: opening it would create its target, wherever that is.
    throw refused(`path: ${file} is a link to a missing file`, { field: 'path', expected: 'a file or no file' });
  }
  if (!inside(root, path)) throw refused(`path: ${file} is outside the conversation's folder`, { field: 'path', expected: `a file inside ${root}` });
  return { root, path };
}

/**
 * Escapes a value for a double-quoted env line when it holds anything a
 * parser would cut on; the bytes stay bytes, never a JS string.
 */
function envValue(value: Uint8Array): Uint8Array {
  const plain = value.every(byte => byte > 0x20 && byte !== 0x22 && byte !== 0x27 && byte !== 0x23 && byte !== 0x5c && byte !== 0x24 && byte !== 0x60 && byte !== 0x7f);
  if (plain) return value.slice();
  const out: number[] = [0x22];
  for (const byte of value) {
    if (byte === 0x0a) out.push(0x5c, 0x6e);
    else if (byte === 0x0d) out.push(0x5c, 0x72);
    else if (byte === 0x22 || byte === 0x5c || byte === 0x24 || byte === 0x60) out.push(0x5c, byte);
    else out.push(byte);
  }
  out.push(0x22);
  const bytes = Uint8Array.from(out);
  out.fill(0);
  return bytes;
}

/**
 * Writes `KEY=<value>` into an env file the repository ignores, setting it on
 * every line that sets the key or adding one, every other line as it was.
 */
export async function writeSecret(core: Core, threadId: ThreadId, cwd: string, use: SecretWriteUse, value: Uint8Array, delivery?: SecretDelivery): Promise<SecretUseResult> {
  if (typeof use.key !== 'string' || !VARIABLE.test(use.key)) throw refused('key: expected an env variable name, letters, digits and _', { field: 'key', expected: VARIABLE.source });
  const { root, path } = containedPath(cwd, use.path);
  const rel = relative(root, path).split(sep).join('/');
  const tracked = await git(core, threadId, root, ['ls-files', '--error-unmatch', '--', rel], undefined, 'checking a secret file');
  if (tracked.code === 0) throw refused(`path: ${rel} is tracked by git, so the value would be committed`, { field: 'path', expected: 'a file git does not track' });
  if (use.allowUnignored !== true) {
    const ignored = await git(core, threadId, root, ['check-ignore', '-q', '--', rel], undefined, 'checking a secret file');
    if (ignored.code !== 0) throw refused(`path: git does not ignore ${rel}; add it to .gitignore or pass --allow-unignored`, { field: 'path', expected: 'a file git check-ignore ignores' });
  }
  // O_NOFOLLOW refuses a link swapped in since the checks above; Windows has no such flag.
  let fd: number;
  try { fd = openSync(path, constants.O_RDWR | constants.O_CREAT | (constants.O_NOFOLLOW ?? 0), 0o600); } catch (error) {
    throw refused(`path: could not open ${rel} (${(error as NodeJS.ErrnoException).code ?? 'unknown error'})`, { field: 'path', expected: 'a regular file inside the folder, not a link' });
  }
  let quoted: Uint8Array | null = null;
  try {
    if (!fstatSync(fd).isFile()) throw refused(`path: ${rel} is not a file`, { field: 'path', expected: 'a file' });
    const before = readFileSync(fd, 'utf8');
    const eol = before.includes('\r\n') ? '\r\n' : '\n';
    const lines = before.length === 0 ? [] : before.split(/\r?\n/);
    const trailing = lines.at(-1) === '';
    if (trailing) lines.pop();
    const line = new RegExp(`^(\\s*)(export\\s+)?${use.key}\\s*=`);
    // Every line that sets the key gets the value in place, its indent and `export` kept: dotenv reads the
    // last one, and a shell branch (`if` / `else`) that set it keeps its body.
    const parts: (string | null)[] = [];
    let text = '';
    lines.forEach((row, index) => {
      const match = line.exec(row);
      if (index > 0) text += eol;
      if (!match) { text += row; return; }
      parts.push(`${text}${match[1]}${match[2] === undefined ? '' : 'export '}${use.key}=`, null);
      text = '';
    });
    const replaced = parts.length > 0;
    if (!replaced) parts.push(lines.length > 0 ? `${text}${eol}${use.key}=` : `${use.key}=`, null);
    parts.push(replaced ? `${text}${trailing ? eol : ''}` : eol);
    const secret = quoted = envValue(value);
    // The mode applies only to a new file: an existing one readable by others is narrowed too.
    if (process.platform !== 'win32') fchmodSync(fd, 0o600);
    ftruncateSync(fd, 0);
    if (delivery) delivery.delivered = true;
    let offset = 0;
    for (const part of parts) {
      const bytes = part === null ? secret : encoder.encode(part);
      offset += writeSync(fd, bytes, 0, bytes.length, offset);
    }
    return { action: 'write', path, replaced };
  } finally {
    closeSync(fd);
    quoted?.fill(0);
  }
}

/** Reads a stream whole up to the cap, dropping the rest so the child never blocks on a full pipe. */
async function capped(stream: ReadableStream<Uint8Array>): Promise<{ bytes: Uint8Array; truncated: boolean }> {
  const chunks: Uint8Array[] = [];
  let size = 0;
  let truncated = false;
  for await (const chunk of stream) {
    if (size >= SECRET_OUTPUT_BYTES) { truncated = true; continue; }
    const room = SECRET_OUTPUT_BYTES - size;
    chunks.push(chunk.length > room ? chunk.subarray(0, room) : chunk);
    truncated ||= chunk.length > room;
    size += Math.min(chunk.length, room);
  }
  const bytes = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.length; }
  return { bytes, truncated };
}

interface PreparedSecretExec extends Omit<SecretExecUse, 'env'> {
  env: Record<string, string | undefined>;
  timeoutMs: number;
  threadCwd: string;
}

export function prepareSecretExec(cwd: string, use: SecretExecUse): PreparedSecretExec {
  if (typeof use.command !== 'string' || use.command.trim().length === 0) throw refused('command: expected the program to run', { field: 'command', expected: 'a program name or path' });
  if (!Array.isArray(use.args) || use.args.some(arg => typeof arg !== 'string')) throw refused('args: expected a list of strings', { field: 'args', expected: 'string[]' });
  if (use.checkArgs !== undefined && (use.action !== 'pipe' || !Array.isArray(use.checkArgs) || use.checkArgs.some(arg => typeof arg !== 'string'))) {
    throw refused('checkArgs: expected a list of strings for a pipe recipient check', { field: 'checkArgs', expected: 'string[] on pipe' });
  }
  if (use.action === 'run' && (typeof use.as !== 'string' || !VARIABLE.test(use.as))) throw refused('as: expected an env variable name, letters, digits and _', { field: 'as', expected: VARIABLE.source });
  const timeoutMs = use.timeoutMs === undefined ? RUN_TIMEOUT_MS : use.timeoutMs;
  if (!Number.isInteger(timeoutMs) || timeoutMs < 1000 || timeoutMs > RUN_MAX_TIMEOUT_MS) throw refused(`timeoutMs: expected 1000 to ${RUN_MAX_TIMEOUT_MS}`, { field: 'timeoutMs', expected: `1000..${RUN_MAX_TIMEOUT_MS}` });
  if (use.cwd !== undefined && typeof use.cwd !== 'string') throw refused('cwd: expected a folder path', { field: 'cwd', expected: `a folder inside ${cwd}` });
  const workdir = use.cwd === undefined || use.cwd === '' ? cwd : resolve(cwd, use.cwd);
  let root: string;
  try { root = realpathSync(cwd); } catch { throw refused(`cwd: the conversation's folder ${cwd} does not exist`, { field: 'cwd', expected: cwd }); }
  let real: string;
  try { real = realpathSync(workdir); } catch { throw refused(`cwd: ${use.cwd} does not exist`, { field: 'cwd', expected: `a folder inside ${root}` }); }
  if (real !== root && !inside(root, real)) {
    // The usual cause is a shell left in a scratch folder: the command itself may stay there.
    throw refused(`cwd: ${use.cwd} is outside the conversation's folder ${root}; run it from ${root} (cd there first), naming a program or script elsewhere by absolute path. The ref was not used`, { field: 'cwd', expected: `a folder inside ${root}` });
  }
  const base = use.env !== undefined && typeof use.env === 'object' ? use.env : process.env;
  return { ...use, cwd: real, threadCwd: root, timeoutMs, env: { ...base } };
}

export async function checkSecretRecipient(core: Core, threadId: ThreadId, use: PreparedSecretExec, mask: (text: string) => string, connection: Connection | undefined): Promise<void> {
  const checked = await execSecret(core, threadId, { ...use, args: use.checkArgs! }, undefined, mask, connection);
  if (checked.timedOut || checked.exitCode !== 0) {
    const reason = checked.timedOut ? 'timed out' : checked.exitCode === null ? 'was stopped' : `exited with code ${checked.exitCode}`;
    throw refused(`recipient check ${reason}; fix its configuration and retry with the same ref`, { field: 'checkArgs', expected: 'a recipient check that exits successfully' });
  }
}

/**
 * With no value, the same launcher checks the pipe recipient with empty stdin.
 * A launcher refusal its route can avoid (`retryOn`) runs the use once more.
 */
export async function execSecret(
  core: Core, threadId: ThreadId, use: PreparedSecretExec, value: Uint8Array | undefined, mask: (text: string) => string,
  connection: Connection | undefined, delivery?: SecretDelivery, retried = false,
): Promise<Extract<SecretUseResult, { action: 'run' | 'pipe' }>> {
  const recipient = use.action === 'pipe'
    ? core.procs.platform.secretPipeRecipient?.(use.command, use.args, use.env, use.threadCwd)
    : undefined;
  const { command, args } = recipient ?? use;
  const env = { ...(recipient?.env ?? use.env) };
  // Bun takes its own copy at spawn. Drop the transient JS string even if spawn throws.
  if (use.action === 'run' && value !== undefined) env[use.as!] = new TextDecoder().decode(value);
  let spawned;
  try {
    spawned = core.procs.spawnPiped(threadId, command, args, { cwd: use.cwd, env, agentRoot: false, extraPipes: recipient?.versionRefusal ? 1 : 0 });
    if (use.action === 'run' && value !== undefined && delivery) delivery.delivered = true;
  } finally { if (use.action === 'run') delete env[use.as!]; }
  let timedOut = false;
  const stop = (): void => { try { spawned.stop(); } catch { /* already gone */ } };
  const timer = setTimeout(() => { timedOut = true; stop(); }, use.timeoutMs);
  const detach = connection?.onClose?.(stop);
  const reportFd = recipient?.versionRefusal ? spawned.proc.stdio[3] : null;
  let retry = false;
  try {
    const stdin = spawned.proc.stdin;
    let inputError: unknown;
    try {
      if (use.action === 'pipe' && value !== undefined) {
        if (delivery) delivery.delivered = true;
        stdin.write(value);
      }
      await stdin.end();
    } catch (error) { inputError = error; }
    const [stdout, stderr, exitCode] = await Promise.all([capped(spawned.proc.stdout), capped(spawned.proc.stderr), spawned.exited]);
    const decoder = new TextDecoder();
    const rawStderr = decoder.decode(stderr.bytes);
    const result = {
      action: use.action, exitCode, timedOut,
      stdout: mask(decoder.decode(stdout.bytes)), stderr: mask(rawStderr),
      truncated: stdout.truncated || stderr.truncated,
    };
    stdout.bytes.fill(0);
    stderr.bytes.fill(0);
    const refusal = reportFd != null && recipient?.versionRefusal?.(reportFd, exitCode, rawStderr);
    if (refusal) {
      // The launcher refused before the recipient started: the value went nowhere.
      if (delivery) delivery.delivered = false;
      if (retried || refusal !== recipient?.retryOn) throw new SecretLauncherVersionRefusal(refusal, result.stderr);
      retry = true;
    } else {
      if (inputError !== undefined) throw inputError;
      return result;
    }
  } finally {
    if (reportFd != null) closeSync(reportFd);
    clearTimeout(timer);
    detach?.();
  }
  return execSecret(core, threadId, use, value, mask, connection, delivery, retry);
}
