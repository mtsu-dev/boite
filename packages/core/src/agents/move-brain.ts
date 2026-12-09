/**
 * A moved mochi's whole brain folder (`move.ts`). The machine it leaves reads
 * every file once, byte for byte, and lists them in a manifest: each file's
 * path from the brain's top, its size and its SHA-256, and every folder. The
 * manifest and the files travel as blobs named by that print, several to a
 * request and a large one in pieces (`bot.move.files`), since one sealed
 * request stays under `MAX_BODY`. The machine it arrives on stages them under
 * its data folder and checks each print, then writes the whole brain in a
 * temporary folder beside its place and renames it there in one step: a
 * refusal or a failure leaves no half brain.
 *
 * Caps, the same at both ends. A brain may hold `BRAIN_TOTAL_MAX` (4 MiB):
 * about eight times four mochis merged into one with their notebooks, skills
 * and open lists (half a megabyte), and 35 requests of `PIECE_BYTES`, well
 * within the 120 requests a minute a member may send (`coordination-peer.ts`).
 * One file may hold `BRAIN_FILE_MAX` (1 MiB), about thirty full notebooks
 * (`AGENT_NOTEBOOK_MAX`); larger files are logs or data, which belong in a
 * project. `BRAIN_FILES_MAX` files, `BRAIN_DEPTH_MAX` folders deep, paths of
 * `BRAIN_PATH_MAX` characters at most: a brain is notes, not a project tree.
 *
 * A path is relative, with `/` between names; a name the machine it arrives
 * on cannot write is refused before anything is written, naming the file:
 * `..`, a link, a control character anywhere, and on Windows a reserved
 * device name, `< > : " | ? *`, a final dot or space, two names that differ
 * only by case, or a full path past what Windows tools read.
 */
import { createHash } from 'node:crypto';
import { closeSync, existsSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, renameSync, rmdirSync, rmSync, statSync, writeSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { AGENT_DOMAINS_FILE, AGENT_OPEN_FILE, notebookName, parseOpenItem, type AgentMovePreview, type Os } from '@boite/contracts';
import { refused } from '../errors.ts';
import { checkBrainPath, createBrainFile, readBrainBytes, rewriteBrainFile, TEMPORARY_FILE } from './brain-files.ts';
import { MEMORY_ARCHIVE } from './context.ts';
import { NOTEBOOKS } from './notebooks.ts';

/** What a moved brain may weigh in all. */
export const BRAIN_TOTAL_MAX = 4 * 1024 * 1024;
/** What one file of it may weigh; the manifest too. */
export const BRAIN_FILE_MAX = 1024 * 1024;
export const BRAIN_FILES_MAX = 2_000;
/** Names in a path, the file's own included. */
export const BRAIN_DEPTH_MAX = 12;
/** Characters of a path from the brain's top. */
export const BRAIN_PATH_MAX = 240;
/** UTF-8 bytes of one name: what every file system takes. */
const NAME_BYTES_MAX = 255;
/** The longest full path Windows tools read (`MAX_PATH` less its end). */
const WINDOWS_FULL_PATH_MAX = 259;
/** Raw bytes in one `bot.move.files` request: base64 makes 160 000, under `MAX_BODY` with the envelope. */
export const PIECE_BYTES = 120_000;
/** What one move may stage on the machine it arrives on: the brain, files the source changed on the way, and their manifests. */
const STAGED_MAX = 2 * BRAIN_TOTAL_MAX + 4 * BRAIN_FILE_MAX;
/** Moves from one machine staged at once; an older one is dropped past an hour without a piece. */
const STAGED_MOVES_MAX = 4;
const STALE_MS = 60 * 60_000;
/** The files every brain had before a move carried the whole folder: all a machine without `features.botMoveBrain` takes. */
export const PLAIN_FILES: readonly string[] = ['AGENTS.md', 'MEMORY.md', MEMORY_ARCHIVE];

export interface BrainFile { path: string; size: number; sha: string }
/** Every file and folder of a brain, sorted by path. */
export interface BrainManifest { v: 1; files: BrainFile[]; folders: string[] }
/** A brain as the machine it leaves read it: its manifest, the manifest's print and bytes, and each file's bytes by print. */
export interface BrainRead { manifest: BrainManifest; sha: string; bytes: number; blobs: Map<string, Buffer> }
/** One `bot.move.files` piece: `data` is base64 of the blob's bytes from `offset`; `size` is the whole blob's. */
export interface BrainPiece { sha: string; size: number; offset: number; data: Buffer }

export const sha256 = (data: Uint8Array | string): string => createHash('sha256').update(data).digest('hex');
export const isSha = (value: unknown): value is string => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value);

/** This machine's system, as a group member names it. */
export function hostOs(): Os { return process.platform === 'win32' ? 'windows' : process.platform === 'darwin' ? 'macos' : 'linux'; }

/** A size as a person reads it. */
export function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

const CONTROL = /[\u0000-\u001f\u007f]/;
const WINDOWS_FORBIDDEN = /[<>:"|?*]/;
/** Device names Windows keeps, with or without an extension (and spaces before it). */
const WINDOWS_RESERVED = /^(con|prn|aux|nul|conin\$|conout\$|com[0-9¹²³]|lpt[0-9¹²³]) *(\..*)?$/i;

/**
 * Why `path`, relative to a brain's top with `/` between names, cannot be
 * written on a machine running `os`, or null. `null` for `os`: the rules every
 * system shares, the machine's own being unknown.
 */
export function brainPathProblem(path: string, os: Os | null): string | null {
  if (path === '') return 'it has no name';
  if (path.includes('\\')) return 'it holds a backslash, which Windows reads as a folder';
  if (path.startsWith('/') || /^[A-Za-z]:/.test(path)) return 'it is not relative to the brain';
  if (CONTROL.test(path)) return 'it holds a control character';
  if (path.length > BRAIN_PATH_MAX) return `it is longer than the ${BRAIN_PATH_MAX} characters a moved path may be`;
  const names = path.split('/');
  if (names.length > BRAIN_DEPTH_MAX) return `it is more than ${BRAIN_DEPTH_MAX} folders deep`;
  for (const name of names) {
    if (name === '') return 'it has an empty name';
    if (name === '.' || name === '..') return `it holds ${name}, which leaves its folder`;
    if (Buffer.byteLength(name) > NAME_BYTES_MAX) return `the name ${name.slice(0, 40)}… is longer than ${NAME_BYTES_MAX} bytes`;
    if (os !== 'windows') continue;
    if (WINDOWS_FORBIDDEN.test(name)) return `the name ${name} holds one of < > : " | ? *, which Windows refuses`;
    if (/[. ]$/.test(name)) return `the name ${name} ends with a dot or a space, which Windows drops`;
    if (WINDOWS_RESERVED.test(name)) return `${name} is a device name Windows keeps`;
  }
  return null;
}

/**
 * Two paths a machine running `os` would write to the same place: names that
 * differ only by case on Windows and macOS (and by Unicode form on macOS),
 * compared at every folder on the way. Null when there are none.
 */
export function brainClash(paths: Iterable<string>, os: Os | null): [string, string] | null {
  if (os === 'linux') return null;
  const fold = (path: string) => os === 'windows' ? path.toLowerCase() : path.normalize('NFC').toLowerCase();
  const seen = new Map<string, string>();
  for (const path of paths) {
    const names = path.split('/');
    for (let end = 1; end <= names.length; end += 1) {
      const prefix = names.slice(0, end).join('/');
      const had = seen.get(fold(prefix));
      if (had === undefined) seen.set(fold(prefix), prefix);
      else if (had !== prefix) return [had, prefix];
    }
  }
  return null;
}

/** The refusal of a brain that cannot go as it is; `who` is the mochi's name, `path` the file. */
function cannot(who: string, path: string, why: string, data: Record<string, unknown> = {}): never {
  throw refused(`agents.move: ${path} in ${who}'s brain: ${why}`, { field: 'brain', path, ...data });
}

/**
 * Reads the brain at `folder` (under the brains' `root`) for a machine running
 * `os` (null: unknown), refusing what cannot go before reading a byte: a link,
 * anything neither a file nor a folder, a name `os` cannot write, a file or
 * the whole past the caps, naming the largest files and what to do.
 */
export function readBrain(root: string, folder: string, os: Os | null, who: string): BrainRead {
  checkBrainPath(root, folder, true);
  const found: { path: string; full: string; size: number }[] = [];
  const folders: string[] = [];
  const walk = (at: string, prefix: string, depth: number) => {
    for (const entry of readdirSync(at).sort()) {
      const full = join(at, entry);
      const path = prefix === '' ? entry : `${prefix}/${entry}`;
      const stat = lstatSync(full);
      if (stat.isSymbolicLink()) cannot(who, path, `it is a link; a move carries files only, so replace the link at ${full} with the file or folder itself`, { expected: 'files and folders, no link' });
      if (stat.isDirectory()) {
        if (depth >= BRAIN_DEPTH_MAX) cannot(who, path, `it is more than ${BRAIN_DEPTH_MAX} folders deep; move it out of ${folder}`);
        folders.push(path);
        // The other machine takes as many folders as files (`readManifest`), empty ones included.
        if (folders.length > BRAIN_FILES_MAX) cannot(who, path, `the brain holds more than the ${BRAIN_FILES_MAX} folders a move carries; move some out of ${folder}`, { max: BRAIN_FILES_MAX });
        walk(full, path, depth + 1);
        continue;
      }
      if (!stat.isFile()) cannot(who, path, 'it is neither a file nor a folder; remove it from the brain folder');
      // A temporary file a stopped write left: no file of the brain (`merge.ts` skips it too).
      if (TEMPORARY_FILE.test(entry)) continue;
      found.push({ path, full, size: stat.size });
      if (found.length > BRAIN_FILES_MAX) cannot(who, path, `the brain holds more than the ${BRAIN_FILES_MAX} files a move carries; move some out of ${folder}`, { max: BRAIN_FILES_MAX });
    }
  };
  walk(folder, '', 1);
  for (const path of [...folders, ...found.map(file => file.path)]) {
    const problem = brainPathProblem(path, os);
    if (problem !== null) cannot(who, path, `${problem}; rename it in ${folder}, then move ${who} again`, { expected: 'a name the other machine can write' });
  }
  const clash = brainClash([...folders, ...found.map(file => file.path)], os);
  if (clash !== null) cannot(who, clash[1], `${clash[0]} differs from it only by case, and the other machine would write both to one file; rename one of them in ${folder}`, { expected: 'names that differ by more than case' });
  const largest = [...found].sort((a, b) => b.size - a.size);
  const over = largest[0];
  if (over !== undefined && over.size > BRAIN_FILE_MAX) {
    cannot(who, over.path, `it weighs ${sizeText(over.size)}, more than the ${sizeText(BRAIN_FILE_MAX)} a move carries for one file; move it out of ${folder} (a project holds data) or split it, then move ${who} again`, { bytes: over.size, max: BRAIN_FILE_MAX });
  }
  const total = found.reduce((sum, file) => sum + file.size, 0);
  if (total > BRAIN_TOTAL_MAX) {
    const named = largest.slice(0, 3).map(file => `${file.path} (${sizeText(file.size)})`).join(', ');
    throw refused(`agents.move: ${who}'s brain comes to ${sizeText(total)} in ${found.length} files, more than the ${sizeText(BRAIN_TOTAL_MAX)} a move carries; the largest are ${named}: move some out of ${folder} or shorten them, then move ${who} again`, {
      field: 'brain', bytes: total, max: BRAIN_TOTAL_MAX, largest: largest.slice(0, 3).map(file => ({ path: file.path, bytes: file.size })),
    });
  }
  const blobs = new Map<string, Buffer>();
  const files: BrainFile[] = [];
  let bytes = 0;
  for (const file of found) {
    const data = readBrainBytes(root, file.full);
    // Written between the listing and the read: the caps hold for what is read.
    if (data.length > BRAIN_FILE_MAX) cannot(who, file.path, `it grew past ${sizeText(BRAIN_FILE_MAX)} while it was read`);
    bytes += data.length;
    const sha = sha256(data);
    blobs.set(sha, data);
    files.push({ path: file.path, size: data.length, sha });
  }
  if (bytes > BRAIN_TOTAL_MAX) throw refused(`agents.move: ${who}'s brain grew past ${sizeText(BRAIN_TOTAL_MAX)} while it was read; move it again once it is quiet`, { field: 'brain', bytes, max: BRAIN_TOTAL_MAX });
  const manifest: BrainManifest = { v: 1, files, folders };
  const text = Buffer.from(manifestText(manifest));
  const sha = sha256(text);
  blobs.set(sha, text);
  return { manifest, sha, bytes, blobs };
}

/** The manifest as it travels: one `[path, size, sha]` a file. */
function manifestText(manifest: BrainManifest): string {
  return JSON.stringify({ v: 1, files: manifest.files.map(file => [file.path, file.size, file.sha]), folders: manifest.folders });
}

/**
 * The manifest the machine it arrives on received, checked for this machine
 * (`os`) before anything is written; a refusal names the file.
 */
export function readManifest(data: Buffer, os: Os): BrainManifest {
  let raw: unknown;
  try { raw = JSON.parse(data.toString('utf8')); } catch { throw refused('bot.move.brain: its manifest is not JSON', { field: 'brain.manifest' }); }
  const value = raw as { v?: unknown; files?: unknown; folders?: unknown } | null;
  if (value === null || typeof value !== 'object' || value.v !== 1 || !Array.isArray(value.files) || !Array.isArray(value.folders)) {
    throw refused('bot.move.brain: its manifest is not one this machine reads; update Boite on both machines', { field: 'brain.manifest', expected: '{ v: 1, files, folders }' });
  }
  if (value.files.length > BRAIN_FILES_MAX || value.folders.length > BRAIN_FILES_MAX) throw refused(`bot.move.brain: more than ${BRAIN_FILES_MAX} files or folders`, { field: 'brain.manifest', max: BRAIN_FILES_MAX });
  const refuse = (path: string, why: string): never => { throw refused(`bot.move.brain: ${path}: ${why}`, { field: 'brain', path }); };
  const files: BrainFile[] = [];
  const seen = new Set<string>();
  let total = 0;
  for (const entry of value.files as unknown[]) {
    if (!Array.isArray(entry) || entry.length !== 3 || typeof entry[0] !== 'string') throw refused('bot.move.brain: expected [path, size, sha] for each file', { field: 'brain.manifest' });
    const [path, size, sha] = entry as [string, unknown, unknown];
    const problem = brainPathProblem(path, os);
    if (problem !== null) refuse(path, `${problem}; rename it on the machine it comes from`);
    if (typeof size !== 'number' || !Number.isInteger(size) || size < 0 || size > BRAIN_FILE_MAX) refuse(path, `expected a size up to ${BRAIN_FILE_MAX} bytes`);
    if (!isSha(sha)) refuse(path, 'expected a SHA-256 print');
    if (seen.has(path)) refuse(path, 'it is listed twice');
    seen.add(path);
    total += size as number;
    files.push({ path, size: size as number, sha: sha as string });
  }
  if (total > BRAIN_TOTAL_MAX) throw refused(`bot.move.brain: the brain comes to ${sizeText(total)}, more than the ${sizeText(BRAIN_TOTAL_MAX)} a move carries`, { field: 'brain', bytes: total, max: BRAIN_TOTAL_MAX });
  const folders: string[] = [];
  for (const path of value.folders as unknown[]) {
    if (typeof path !== 'string') throw refused('bot.move.brain: expected a path for each folder', { field: 'brain.manifest' });
    const problem = brainPathProblem(path, os);
    if (problem !== null) refuse(path, `${problem}; rename it on the machine it comes from`);
    if (seen.has(path)) refuse(path, 'it is listed as a file and as a folder');
    folders.push(path);
  }
  // A file a path goes through as if it were a folder: another file's, or a folder's, which an empty folder has alone.
  for (const path of [...folders, ...files.map(file => file.path)]) {
    const names = path.split('/');
    for (let end = 1; end < names.length; end += 1) if (seen.has(names.slice(0, end).join('/'))) refuse(path, `${names.slice(0, end).join('/')} is a file, not a folder`);
  }
  const clash = brainClash([...folders, ...files.map(file => file.path)], os);
  if (clash !== null) refuse(clash[1], `${clash[0]} differs from it only by case, and this machine would write both to one file; rename one of them on the machine it comes from`);
  return { v: 1, files, folders };
}

/** What a brain holds, counted as the move window and the arrival note say it. `open`: its `OPEN.md`, when it has one. */
export function brainCounts(files: readonly BrainFile[], open: string | null): AgentMovePreview['brain'] {
  let notebooks = 0, others = 0;
  const skills = new Set<string>(), runs = new Set<string>();
  for (const { path } of files) {
    const names = path.split('/');
    // `domains.json` lists a merged mochi's domains, which its notebooks hold: counted with them, not as a file of its own.
    if (names.length === 1 && (PLAIN_FILES.includes(path) || path === AGENT_OPEN_FILE || path === AGENT_DOMAINS_FILE)) continue;
    if (names[0] === NOTEBOOKS && names.length === 2 && path.endsWith('.md')) {
      const name = names[1]!.slice(0, -3);
      const checked = notebookName(name);
      if (!('refused' in checked) && checked.name === name) { notebooks += 1; continue; }
    }
    if (names[0] === 'skills' && names.length > 1) {
      // A skill is `<name>/SKILL.md` or `<name>.md`, as the merge counts them; a skill's other files belong to it.
      if (names.length === 2 ? names[1]!.toLowerCase().endsWith('.md') : names.length === 3 && names[2] === 'SKILL.md') skills.add(names[1]!.replace(/\.md$/i, '').toLowerCase());
      continue;
    }
    if (names[0] === 'runs' && names.length > 1) { runs.add(names[1]!); continue; }
    others += 1;
  }
  const openItems = open === null ? 0 : open.split('\n').filter(line => parseOpenItem(line) !== null).length;
  return { files: files.length, bytes: files.reduce((sum, file) => sum + file.size, 0), notebooks, skills: skills.size, openItems, runs: runs.size, others };
}

/** Whether the brain holds only the files every Boite carried: a machine without `features.botMoveBrain` takes it whole. */
export function plainBrain(files: readonly BrainFile[]): boolean {
  return files.every(file => PLAIN_FILES.includes(file.path));
}

/** The first full path of `files` under `folder` past what Windows tools read, with its length; null when all fit. */
export function tooLong(folder: string, files: readonly { path: string }[]): { path: string; length: number } | null {
  for (const file of files) {
    const length = join(folder, ...file.path.split('/')).length;
    if (length > WINDOWS_FULL_PATH_MAX) return { path: file.path, length };
  }
  return null;
}
export { WINDOWS_FULL_PATH_MAX };

/** The refusal of a file whose bytes are not the size its manifest lists, which the caps and the counts read. */
export function wrongSize(file: BrainFile, length: number): Error {
  return refused(`bot.move.brain: ${file.path}: it is ${length} bytes, not the ${file.size} its manifest lists; nothing of the brain was written`, { field: 'brain', path: file.path, bytes: length, expected: file.size });
}

/**
 * Writes the brain of `manifest` at `path` (under the brains' `root`): every
 * folder and file in `temp`, a new folder beside it, each file read back and
 * checked against its print, then `temp` renamed to `path`. A folder already
 * at `path` that holds files stays, renamed beside it; an empty one goes. A
 * failure removes `temp` and leaves `path` as it was.
 */
export function placeBrain(root: string, path: string, temp: string, manifest: BrainManifest, blob: (sha: string) => Buffer): void {
  checkBrainPath(root, dirname(path), true);
  mkdirSync(dirname(path), { recursive: true });
  checkBrainPath(root, temp, true);
  mkdirSync(temp);
  try {
    for (const folder of manifest.folders) makeFolder(root, join(temp, ...folder.split('/')));
    for (const file of manifest.files) {
      const full = join(temp, ...file.path.split('/'));
      const data = blob(file.sha);
      if (data.length !== file.size) throw wrongSize(file, data.length);
      makeFolder(root, dirname(full));
      createBrainFile(root, full, data);
    }
    // What lies on disk is what left the other machine.
    for (const file of manifest.files) {
      if (sha256(readBrainBytes(root, join(temp, ...file.path.split('/')))) !== file.sha) throw refused(`bot.move.brain: ${file.path} did not write as it came; nothing of the brain was kept`, { field: 'brain', path: file.path });
    }
    if (existsSync(path)) {
      checkBrainPath(root, path, true);
      if (readdirSync(path).length === 0) rmdirSync(path);
      else renameSync(path, `${path}-before-move-${new Date().toISOString().replace(/[:.]/g, '-')}`);
    }
    renameSync(temp, path);
  } catch (error) {
    rmSync(temp, { recursive: true, force: true });
    throw error;
  }
}

/** A folder of the brain and those above it, none through a link. */
function makeFolder(root: string, folder: string): void {
  checkBrainPath(root, folder, true);
  mkdirSync(folder, { recursive: true });
}

/** One file of a brain the mochi lives in, written whole through a temporary file (`rewriteBrainFile`). */
export function writeBrainEntry(root: string, brain: string, path: string, data: Uint8Array): void {
  const full = join(brain, ...path.split('/'));
  makeFolder(root, dirname(full));
  rewriteBrainFile(root, full, data);
}

/** One folder of a brain the mochi lives in. */
export function makeBrainFolder(root: string, brain: string, path: string): void {
  makeFolder(root, join(brain, ...path.split('/')));
}

/** The print of one file of a brain the mochi lives in, or null when it is gone or unreadable. */
export function brainEntryPrint(root: string, brain: string, path: string): string | null {
  try { return sha256(readBrainBytes(root, join(brain, ...path.split('/')))); } catch { return null; }
}

/** Removes one file of a brain the mochi lives in, never through a link. */
export function removeBrainEntry(root: string, brain: string, path: string): void {
  const full = join(brain, ...path.split('/'));
  checkBrainPath(root, full);
  rmSync(full, { force: true });
}

/**
 * Blobs of moves arriving on this machine, under `<data>/agent-moves-in/`:
 * a folder per source machine and request, each blob under its print once
 * whole and checked, `<print>.part` while its pieces arrive. A request's
 * folder goes once its move is written or refused; all of them at start.
 */
export class BrainStaging {
  readonly #root: string;
  /** Bytes staged by request folder, read from disk the first time. */
  readonly #weights = new Map<string, number>();
  constructor(root: string) { this.#root = root; }

  /** Every staged move goes: a core that stopped mid-move is sent the missing pieces again. */
  clear(): void {
    rmSync(this.#root, { recursive: true, force: true });
    this.#weights.clear();
  }

  #folder(source: string, requestId: string): string {
    return join(this.#root, sha256(source).slice(0, 16), sha256(requestId).slice(0, 32));
  }

  /** Whether the blob is staged whole (checked again when read, `blob`). */
  has(source: string, requestId: string, sha: string): boolean {
    return existsSync(join(this.#folder(source, requestId), sha));
  }

  /** The size of a blob staged whole, or null when it is not. */
  size(source: string, requestId: string, sha: string): number | null {
    try { return statSync(join(this.#folder(source, requestId), sha)).size; } catch { return null; }
  }

  /**
   * Which of `shas` are staged whole, or `kept` (the move wrote them already),
   * and how far each other one goes: what the sender still has to send.
   */
  ask(source: string, requestId: string, shas: readonly string[], kept: ReadonlySet<string>): { held: string[]; at: Record<string, number> } {
    const folder = this.#folder(source, requestId);
    const held: string[] = [];
    const at: Record<string, number> = {};
    for (const sha of new Set(shas)) {
      if (kept.has(sha) || existsSync(join(folder, sha))) { held.push(sha); continue; }
      try { at[sha] = statSync(join(folder, `${sha}.part`)).size; } catch { /* nothing of it yet */ }
    }
    return { held, at };
  }

  /** The blob's bytes, checked against its print again, or null when it is not staged whole. */
  blob(source: string, requestId: string, sha: string): Buffer | null {
    const path = join(this.#folder(source, requestId), sha);
    let data: Buffer;
    try { data = readFileSync(path); } catch { return null; }
    if (sha256(data) === sha) return data;
    rmSync(path, { force: true });
    this.#weights.delete(this.#folder(source, requestId));
    return null;
  }

  drop(source: string, requestId: string): void {
    const folder = this.#folder(source, requestId);
    rmSync(folder, { recursive: true, force: true });
    this.#weights.delete(folder);
  }

  /**
   * Writes each piece where it goes in its blob. A blob whose bytes are all
   * there is checked against its print and kept under it. Answers the prints
   * held whole, and how far each other blob of `pieces` goes: a piece past
   * that end (one lost, or the folder cleared by a restart) is not written,
   * and the sender goes on from there.
   */
  put(source: string, requestId: string, pieces: readonly BrainPiece[]): { held: string[]; at: Record<string, number> } {
    const folder = this.#folder(source, requestId);
    if (!existsSync(folder)) this.#open(folder);
    let weight = this.#weight(folder);
    const held: string[] = [];
    const at: Record<string, number> = {};
    try {
      for (const piece of pieces) {
        const done = join(folder, piece.sha);
        if (existsSync(done)) { if (!held.includes(piece.sha)) held.push(piece.sha); delete at[piece.sha]; continue; }
        const part = `${done}.part`;
        const current = existsSync(part) ? statSync(part).size : 0;
        if (piece.offset > current) { at[piece.sha] = current; continue; }
        const end = piece.offset + piece.data.length;
        const grows = Math.max(0, end - current);
        if (weight + grows > STAGED_MAX) throw refused(`bot.move.files: this move staged ${sizeText(weight)} here, more than the ${sizeText(STAGED_MAX)} one move may; move the mochi again`, { field: 'pieces', max: STAGED_MAX });
        const fd = openSync(part, existsSync(part) ? 'r+' : 'wx');
        try { for (let written = 0; written < piece.data.length;) written += writeSync(fd, piece.data, written, piece.data.length - written, piece.offset + written); }
        finally { closeSync(fd); }
        weight += grows;
        const size = Math.max(current, end);
        if (size < piece.size) { at[piece.sha] = size; continue; }
        const data = readFileSync(part);
        if (data.length !== piece.size || sha256(data) !== piece.sha) {
          rmSync(part, { force: true });
          weight -= size;
          throw refused(`bot.move.files: the ${data.length} bytes received for ${piece.sha.slice(0, 12)} do not match their print; move the mochi again`, { field: 'pieces', sha: piece.sha });
        }
        renameSync(part, done);
        delete at[piece.sha];
        held.push(piece.sha);
      }
    } finally { this.#weights.set(folder, weight); }
    return { held, at };
  }

  /** A new request's folder: stale ones of that machine go, and a machine stages a few moves at once. */
  #open(folder: string): void {
    const parent = dirname(folder);
    mkdirSync(parent, { recursive: true });
    const now = Date.now();
    for (const entry of readdirSync(parent)) {
      const path = join(parent, entry);
      try { if (now - statSync(path).mtimeMs > STALE_MS) { rmSync(path, { recursive: true, force: true }); this.#weights.delete(path); } } catch { /* gone meanwhile */ }
    }
    if (readdirSync(parent).length >= STAGED_MOVES_MAX) throw refused(`bot.move.files: ${STAGED_MOVES_MAX} moves from that machine are arriving here already; finish them, or move again in an hour`, { field: 'requestId', max: STAGED_MOVES_MAX });
    mkdirSync(folder);
  }

  #weight(folder: string): number {
    const known = this.#weights.get(folder);
    if (known !== undefined) return known;
    let weight = 0;
    for (const entry of readdirSync(folder)) { try { weight += statSync(join(folder, entry)).size; } catch { /* gone meanwhile */ } }
    this.#weights.set(folder, weight);
    return weight;
  }
}

/**
 * Packs the blobs `shas` into `bot.move.files` requests of at most
 * `PIECE_BYTES`, from where each one is (`from`, 0 when absent).
 */
export function packPieces(shas: readonly string[], blobs: ReadonlyMap<string, Buffer>, from: ReadonlyMap<string, number>): BrainPiece[] {
  const pieces: BrainPiece[] = [];
  let room = PIECE_BYTES;
  for (const sha of shas) {
    const data = blobs.get(sha)!;
    let offset = from.get(sha) ?? 0;
    if (data.length === 0 && offset === 0) { pieces.push({ sha, size: 0, offset: 0, data }); continue; }
    while (offset < data.length && room > 0) {
      const length = Math.min(room, data.length - offset);
      pieces.push({ sha, size: data.length, offset, data: data.subarray(offset, offset + length) });
      offset += length;
      room -= length;
    }
    if (room <= 0) break;
  }
  return pieces;
}

/** The pieces as a `bot.move.files` payload carries them. */
export function piecesPayload(requestId: string, pieces: readonly BrainPiece[]): { v: 1; requestId: string; pieces: { sha: string; size: number; offset: number; data: string }[] } {
  return { v: 1, requestId, pieces: pieces.map(piece => ({ sha: piece.sha, size: piece.size, offset: piece.offset, data: piece.data.toString('base64') })) };
}

/**
 * A `bot.move.files` payload as the machine it arrives on reads it: `ask`, the
 * prints the sender would send, or `pieces` of them. Any other shape is
 * refused with its field.
 */
export function readPieces(raw: unknown): { requestId: string; ask: string[] | null; pieces: BrainPiece[] } {
  const value = raw as { v?: unknown; requestId?: unknown; ask?: unknown; pieces?: unknown } | null;
  if (value === null || typeof value !== 'object' || value.v !== 1) throw refused('bot.move.files.v: expected 1', { field: 'v' });
  if (typeof value.requestId !== 'string' || value.requestId === '' || value.requestId.length > 160) throw refused('bot.move.files.requestId: expected the move\'s request id', { field: 'requestId' });
  if (value.ask !== undefined) {
    if (!Array.isArray(value.ask) || value.ask.length > BRAIN_FILES_MAX + 1 || !value.ask.every(isSha)) throw refused(`bot.move.files.ask: expected at most ${BRAIN_FILES_MAX + 1} SHA-256 prints`, { field: 'ask' });
    return { requestId: value.requestId, ask: value.ask as string[], pieces: [] };
  }
  if (!Array.isArray(value.pieces) || value.pieces.length === 0 || value.pieces.length > BRAIN_FILES_MAX) throw refused(`bot.move.files.pieces: expected 1 to ${BRAIN_FILES_MAX} pieces`, { field: 'pieces' });
  let total = 0;
  const pieces = (value.pieces as unknown[]).map((entry, index): BrainPiece => {
    const piece = entry as { sha?: unknown; size?: unknown; offset?: unknown; data?: unknown } | null;
    const field = `bot.move.files.pieces[${index}]`;
    if (piece === null || typeof piece !== 'object' || !isSha(piece.sha)) throw refused(`${field}.sha: expected a SHA-256 print`, { field: 'pieces' });
    if (typeof piece.size !== 'number' || !Number.isInteger(piece.size) || piece.size < 0 || piece.size > BRAIN_FILE_MAX) throw refused(`${field}.size: expected up to ${BRAIN_FILE_MAX} bytes`, { field: 'pieces' });
    if (typeof piece.offset !== 'number' || !Number.isInteger(piece.offset) || piece.offset < 0 || piece.offset > piece.size) throw refused(`${field}.offset: expected 0 to the blob's size`, { field: 'pieces' });
    if (typeof piece.data !== 'string' || !/^[A-Za-z0-9+/]*={0,2}$/.test(piece.data)) throw refused(`${field}.data: expected base64`, { field: 'pieces' });
    const data = Buffer.from(piece.data, 'base64');
    if (piece.offset + data.length > piece.size || (data.length === 0 && piece.size > 0)) throw refused(`${field}.data: expected bytes within the blob's size`, { field: 'pieces' });
    total += data.length;
    return { sha: piece.sha, size: piece.size, offset: piece.offset, data };
  });
  if (total > PIECE_BYTES) throw refused(`bot.move.files.pieces: more than ${PIECE_BYTES} bytes in one request`, { field: 'pieces', max: PIECE_BYTES });
  return { requestId: value.requestId, ask: null, pieces };
}
