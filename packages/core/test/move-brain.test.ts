import { afterEach, expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { MAX_BODY } from '../src/coordination-wire.ts';
import {
  BRAIN_DEPTH_MAX, BRAIN_FILE_MAX, BRAIN_FILES_MAX, BRAIN_PATH_MAX, BRAIN_TOTAL_MAX, BrainStaging, PIECE_BYTES, WINDOWS_FULL_PATH_MAX,
  brainClash, brainCounts, brainPathProblem, packPieces, piecesPayload, placeBrain, readBrain, readManifest, readPieces, sha256, tooLong,
} from '../src/agents/move-brain.ts';
import { removeDir } from './harness.ts';

/* The brain of a moving mochi as files: the names a machine can write, the brain read as it is, the staging of its pieces and the folder placed whole. */

const dirs: string[] = [];
afterEach(async () => { for (const dir of dirs.splice(0)) await removeDir(dir); });

function temp(): string {
  const dir = mkdtempSync(join(tmpdir(), 'boite-move-brain-'));
  dirs.push(dir);
  return dir;
}

function put(path: string, data: string | Uint8Array): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, data);
}

/** Bytes that are no text: every byte value, then a pattern that never repeats within a piece. */
function binary(size: number, seed = 1): Buffer {
  const data = Buffer.alloc(size);
  let state = seed;
  for (let index = 0; index < size; index += 1) {
    state = (state * 1_103_515_245 + 12_345) >>> 0;
    data[index] = index < 256 ? index : state >>> 24;
  }
  return data;
}

/** The message of what `run` throws, or null when it does not. */
function refusal(run: () => unknown): string | null {
  try { run(); return null; } catch (error) { return (error as Error).message; }
}

const SYSTEMS = [null, 'linux', 'macos', 'windows'] as const;

test('a moved path that leaves the brain or is no name is refused whatever the system', () => {
  for (const os of SYSTEMS) {
    expect(brainPathProblem('../outside.md', os)).toContain('leaves its folder');
    expect(brainPathProblem('notebooks/../../outside.md', os)).toContain('leaves its folder');
    expect(brainPathProblem('./AGENTS.md', os)).toContain('leaves its folder');
    expect(brainPathProblem('/etc/passwd', os)).toContain('not relative to the brain');
    expect(brainPathProblem('C:/Users/x.md', os)).toContain('not relative to the brain');
    expect(brainPathProblem('c:x.md', os)).toContain('not relative to the brain');
    expect(brainPathProblem('notebooks\\x.md', os)).toContain('backslash');
    expect(brainPathProblem('a\u0007b.md', os)).toContain('control character');
    expect(brainPathProblem('a//b.md', os)).toContain('empty name');
    expect(brainPathProblem('', os)).toContain('no name');
    expect(brainPathProblem('x'.repeat(BRAIN_PATH_MAX + 1), os)).toContain(`${BRAIN_PATH_MAX} characters`);
    expect(brainPathProblem(Array.from({ length: BRAIN_DEPTH_MAX + 1 }, () => 'd').join('/'), os)).toContain(`${BRAIN_DEPTH_MAX} folders deep`);
    // 256 bytes in 128 characters: within the path cap, past what a name may hold.
    expect(brainPathProblem(`${'é'.repeat(128)}.md`, os)).toContain('255 bytes');
    expect(brainPathProblem('notebooks/servers.md', os)).toBeNull();
    expect(brainPathProblem('skills/deploy/SKILL.md', os)).toBeNull();
  }
});

test('names Windows cannot write are refused for a Windows machine only, whatever system runs the test', () => {
  for (const name of ['CON', 'con.md', 'Aux.txt', 'nul', 'COM1.md', 'lpt9', 'com¹.md', 'CONIN$', 'conout$.log', 'prn .md']) {
    expect(brainPathProblem(`notebooks/${name}`, 'windows')).toContain('device name Windows keeps');
    for (const os of ['linux', 'macos'] as const) expect(brainPathProblem(`notebooks/${name}`, os)).toBeNull();
  }
  for (const name of ['note:b.md', 'what?.md', 'star*.md', 'pipe|.md', 'quote".md', '<x>.md']) {
    expect(brainPathProblem(name, 'windows')).toContain('which Windows refuses');
    expect(brainPathProblem(name, 'linux')).toBeNull();
  }
  for (const path of ['draft.', 'draft ', 'folder./x.md', 'folder /x.md']) {
    expect(brainPathProblem(path, 'windows')).toContain('ends with a dot or a space');
    expect(brainPathProblem(path, 'macos')).toBeNull();
  }
  // Names that only start like a device name are names like any other.
  for (const name of ['console.md', 'company.md', 'nul2.md', 'com10.md', 'aux_notes.md', 'lpt.md']) expect(brainPathProblem(name, 'windows')).toBeNull();
});

test('names that differ only by case clash on Windows and macOS, at any folder on the way, and never on Linux', () => {
  for (const os of ['windows', 'macos', null] as const) {
    expect(brainClash(['Notes.md', 'notes.md'], os)).toEqual(['Notes.md', 'notes.md']);
    expect(brainClash(['Skills/a.md', 'skills/b.md'], os)).toEqual(['Skills', 'skills']);
    expect(brainClash(['a.md', 'b.md', 'dir/a.md', 'dir/b/a.md'], os)).toBeNull();
  }
  expect(brainClash(['Notes.md', 'notes.md', 'Skills/a.md', 'skills/b.md'], 'linux')).toBeNull();
  // macOS folds the two Unicode forms of one name; Windows keeps them apart.
  expect(brainClash(['caf\u00e9.md', 'cafe\u0301.md'], 'macos')).toEqual(['caf\u00e9.md', 'cafe\u0301.md']);
  expect(brainClash(['caf\u00e9.md', 'cafe\u0301.md'], 'windows')).toBeNull();
});

test('a manifest is checked for this machine before anything is written, and a refusal names the file', () => {
  const sha = sha256('x');
  const manifest = (files: unknown[], folders: unknown[] = []) => Buffer.from(JSON.stringify({ v: 1, files, folders }));
  expect(readManifest(manifest([['AGENTS.md', 1, sha], ['notebooks/a.md', 1, sha]], ['notebooks', 'skills']), 'windows')).toEqual({
    v: 1, files: [{ path: 'AGENTS.md', size: 1, sha }, { path: 'notebooks/a.md', size: 1, sha }], folders: ['notebooks', 'skills'],
  });
  for (const os of ['linux', 'windows'] as const) {
    expect(refusal(() => readManifest(manifest([['../outside.md', 1, sha]]), os))).toContain('../outside.md: it holds .., which leaves its folder');
    expect(refusal(() => readManifest(manifest([['/etc/x.md', 1, sha]]), os))).toContain('/etc/x.md: it is not relative to the brain');
    expect(refusal(() => readManifest(manifest([], ['notebooks/../..']), os))).toContain('notebooks/../..');
    expect(refusal(() => readManifest(manifest([['a.md', 1, sha], ['a.md', 1, sha]]), os))).toContain('a.md: it is listed twice');
    expect(refusal(() => readManifest(manifest([['a', 1, sha], ['a/b.md', 1, sha]]), os))).toContain('a/b.md: a is a file, not a folder');
    expect(refusal(() => readManifest(manifest([['a', 1, sha]], ['a']), os))).toContain('a: it is listed as a file and as a folder');
    // A folder under a file is refused the same, by name: no system writes it.
    expect(refusal(() => readManifest(manifest([['a', 1, sha]], ['a/b']), os))).toContain('a/b: a is a file, not a folder');
    expect(refusal(() => readManifest(manifest([['a/b', 1, sha]], ['a/b/c/d']), os))).toContain('a/b/c/d: a/b is a file, not a folder');
    expect(refusal(() => readManifest(manifest([['big.bin', BRAIN_FILE_MAX + 1, sha]]), os))).toContain(`big.bin: expected a size up to ${BRAIN_FILE_MAX} bytes`);
    expect(refusal(() => readManifest(manifest([['a.md', 1, 'not-a-print']]), os))).toContain('a.md: expected a SHA-256 print');
    expect(refusal(() => readManifest(manifest(Array.from({ length: 5 }, (_, index) => [`part-${index}.bin`, BRAIN_FILE_MAX, sha])), os))).toContain('a move carries');
    expect(refusal(() => readManifest(Buffer.from('not json'), os))).toContain('not JSON');
    expect(refusal(() => readManifest(Buffer.from(JSON.stringify({ v: 2, files: [], folders: [] })), os))).toContain('update Boite on both machines');
  }
  // What only Windows refuses: a device name, a colon (on NTFS a stream of another file), a case twin.
  expect(refusal(() => readManifest(manifest([['notebooks/aux.md', 1, sha]]), 'windows'))).toContain('notebooks/aux.md: aux.md is a device name Windows keeps');
  expect(refusal(() => readManifest(manifest([['note:b.md', 1, sha]]), 'windows'))).toContain('note:b.md: the name note:b.md holds one of');
  expect(refusal(() => readManifest(manifest([['Notes.md', 1, sha], ['notes.md', 1, sha]]), 'windows'))).toContain('notes.md: Notes.md differs from it only by case');
  expect(readManifest(manifest([['notebooks/aux.md', 1, sha], ['note:b.md', 1, sha], ['Notes.md', 1, sha], ['notes.md', 1, sha]]), 'linux').files).toHaveLength(4);
});

test('a brain is read as it is: binary bytes unchanged, temporary files aside, links refused with their path', () => {
  const root = temp();
  const brain = join(root, 'ada', 'brain');
  const logo = binary(4_000);
  put(join(brain, 'AGENTS.md'), '# Ada\n');
  put(join(brain, 'empty.md'), '');
  put(join(brain, 'assets', 'logo.bin'), logo);
  put(join(brain, 'notebooks', 'servers.md'), '# servers\n');
  put(join(brain, 'skills', 'deploy', 'SKILL.md'), '---\nname: deploy\n---\n');
  mkdirSync(join(brain, 'runs'));
  // What a stopped rewrite leaves behind is no file of the brain.
  put(join(brain, '.MEMORY.md.0123456789abcdef01234567.tmp'), 'half written');
  const read = readBrain(root, brain, 'windows', 'Ada');
  expect(read.manifest.files.map(file => file.path)).toEqual(['AGENTS.md', 'assets/logo.bin', 'empty.md', 'notebooks/servers.md', 'skills/deploy/SKILL.md']);
  expect(read.manifest.folders).toEqual(['assets', 'notebooks', 'runs', 'skills', 'skills/deploy']);
  expect(read.blobs.get(sha256(logo))!.equals(logo)).toBe(true);
  expect(read.bytes).toBe(6 + 0 + 4_000 + 10 + 21);
  expect(JSON.parse(read.blobs.get(read.sha)!.toString('utf8')).files[1]).toEqual(['assets/logo.bin', 4_000, sha256(logo)]);
  expect(brainCounts(read.manifest.files, null)).toEqual({ files: 5, bytes: read.bytes, notebooks: 1, skills: 1, openItems: 0, runs: 0, others: 2 });

  // A link anywhere in it: refused, naming it, before a byte is read.
  const outside = join(root, 'outside');
  mkdirSync(outside);
  symlinkSync(outside, join(brain, 'notebooks', 'linked'), process.platform === 'win32' ? 'junction' : 'dir');
  const linked = refusal(() => readBrain(root, brain, 'linux', 'Ada'));
  expect(linked).toContain('notebooks/linked in Ada\'s brain: it is a link');
  expect(readdirSync(outside)).toEqual([]);
});

test('a brain past the caps is refused before it travels: the file too large by name, and the three largest when the whole is', () => {
  const root = temp();
  const one = join(root, 'one', 'brain');
  put(join(one, 'AGENTS.md'), '# One\n');
  put(join(one, 'exports', 'dump.bin'), binary(BRAIN_FILE_MAX + 1));
  expect(refusal(() => readBrain(root, one, 'linux', 'One'))).toContain('exports/dump.bin in One\'s brain: it weighs 1.0 MB, more than the 1.0 MB a move carries for one file; move it out of');

  const all = join(root, 'all', 'brain');
  for (const [name, size] of [['a.bin', 1_000_000], ['b.bin', 990_000], ['c.bin', 980_000], ['d.bin', 970_000], ['e.bin', 960_000]] as const) put(join(all, 'data', name), binary(size, size));
  const whole = refusal(() => readBrain(root, all, 'linux', 'All'));
  expect(whole).toContain(`All's brain comes to 4.7 MB in 5 files, more than the ${BRAIN_TOTAL_MAX / 1024 / 1024}.0 MB a move carries; the largest are data/a.bin (977 KB), data/b.bin (967 KB), data/c.bin (957 KB): move some out of`);
  expect(whole).not.toContain('d.bin');

  // A name the other machine cannot write: refused for that machine, naming it and what to do.
  const named = join(root, 'named', 'brain');
  put(join(named, 'notebooks', 'aux.md'), '# aux\n');
  expect(refusal(() => readBrain(root, named, 'windows', 'Named'))).toContain('notebooks/aux.md in Named\'s brain: aux.md is a device name Windows keeps; rename it in');
  expect(readBrain(root, named, 'linux', 'Named').manifest.files.map(file => file.path)).toEqual(['notebooks/aux.md']);

  // More folders than the other machine takes, empty ones included: refused here, naming one, not there once sent.
  const hollow = join(root, 'hollow', 'brain');
  for (let index = 0; index <= BRAIN_FILES_MAX; index += 1) mkdirSync(join(hollow, 'runs', `r${index}`), { recursive: true });
  expect(refusal(() => readBrain(root, hollow, 'linux', 'Hollow'))).toContain(`in Hollow's brain: the brain holds more than the ${BRAIN_FILES_MAX} folders a move carries; move some out of`);
});

test('a full path Windows tools cannot open is found before anything is written', () => {
  const folder = join('C:', 'data', 'agent-workspaces', 'agt_profile_x', 'brain');
  const fits = 'a'.repeat(WINDOWS_FULL_PATH_MAX - folder.length - 1);
  expect(tooLong(folder, [{ path: fits }])).toBeNull();
  expect(tooLong(folder, [{ path: 'AGENTS.md' }, { path: `${fits}b` }])).toEqual({ path: `${fits}b`, length: WINDOWS_FULL_PATH_MAX + 1 });
});

test('staging keeps each piece where it goes, says how far each blob is, and refuses bytes that do not match their print', () => {
  const root = temp();
  const staging = new BrainStaging(join(root, 'in'));
  const data = binary(300_000);
  const sha = sha256(data);
  const other = sha256('kept already');
  const piece = (offset: number, end: number) => ({ sha, size: data.length, offset, data: data.subarray(offset, end) });
  expect(staging.put('desk', 'move-1', [piece(0, 100_000)])).toEqual({ held: [], at: { [sha]: 100_000 } });
  // A piece past where the blob is (the one before it lost) is not written: the answer says where to go on.
  expect(staging.put('desk', 'move-1', [piece(200_000, 300_000)])).toEqual({ held: [], at: { [sha]: 100_000 } });
  // Asked: what the move already wrote counts as held, the rest says how far it is.
  expect(staging.ask('desk', 'move-1', [sha, other, other], new Set([other]))).toEqual({ held: [other], at: { [sha]: 100_000 } });
  // A piece sent twice writes the same bytes again.
  expect(staging.put('desk', 'move-1', [piece(50_000, 150_000)])).toEqual({ held: [], at: { [sha]: 150_000 } });
  expect(staging.put('desk', 'move-1', [piece(150_000, 300_000)])).toEqual({ held: [sha], at: {} });
  expect(staging.blob('desk', 'move-1', sha)!.equals(data)).toBe(true);
  expect(staging.ask('desk', 'move-1', [sha], new Set())).toEqual({ held: [sha], at: {} });
  // Another request, or the same one from another machine, stages apart.
  expect(staging.ask('desk', 'move-2', [sha], new Set())).toEqual({ held: [], at: {} });
  expect(staging.ask('laptop', 'move-1', [sha], new Set())).toEqual({ held: [], at: {} });

  // Bytes that do not make their print: nothing of them is kept.
  const wrong = Buffer.from('not the bytes of that print');
  const claimed = sha256('the bytes of that print');
  expect(refusal(() => staging.put('desk', 'move-3', [{ sha: claimed, size: wrong.length, offset: 0, data: wrong }]))).toContain('do not match their print');
  expect(staging.ask('desk', 'move-3', [claimed], new Set())).toEqual({ held: [], at: {} });

  // An empty file is a blob like another.
  const empty = { sha: sha256(''), size: 0, offset: 0, data: Buffer.alloc(0) };
  expect(staging.put('desk', 'move-4', [empty])).toEqual({ held: [empty.sha], at: {} });
  expect(staging.blob('desk', 'move-4', empty.sha)!.length).toBe(0);

  // Four moves of one machine at a time.
  expect(staging.put('desk', 'move-2', [empty])).toEqual({ held: [empty.sha], at: {} });
  expect(refusal(() => staging.put('desk', 'move-5', [empty]))).toContain('4 moves from that machine are arriving here already');
  staging.drop('desk', 'move-1');
  expect(staging.has('desk', 'move-1', sha)).toBe(false);
  expect(staging.put('desk', 'move-5', [empty])).toEqual({ held: [empty.sha], at: {} });
  staging.clear();
  expect(existsSync(join(root, 'in'))).toBe(false);
});

test('pieces fill one sealed request, and a payload is read back as it was sent; any other shape is refused with its field', () => {
  const big = binary(250_000);
  const small = Buffer.from('small');
  const empty = Buffer.alloc(0);
  const blobs = new Map([[sha256(big), big], [sha256(small), small], [sha256(empty), empty]]);
  const shas = [...blobs.keys()];
  const first = packPieces(shas, blobs, new Map());
  expect(first.map(piece => [piece.offset, piece.data.length])).toEqual([[0, PIECE_BYTES]]);
  const last = packPieces(shas, blobs, new Map([[sha256(big), 2 * PIECE_BYTES]]));
  expect(last.map(piece => [piece.sha, piece.offset, piece.data.length])).toEqual([[sha256(big), 2 * PIECE_BYTES, 10_000], [sha256(small), 0, 5], [sha256(empty), 0, 0]]);
  // The fullest request stays well under what a member may send, before its sealing (base64url, about 4/3).
  const fullest = JSON.stringify(piecesPayload('r'.repeat(160), first));
  expect(Math.ceil(fullest.length * 4 / 3) + 1_000).toBeLessThan(MAX_BODY);

  const sent = JSON.parse(JSON.stringify(piecesPayload('move-1', last)));
  const read = readPieces(sent);
  expect(read.requestId).toBe('move-1');
  expect(read.ask).toBeNull();
  expect(read.pieces.map(piece => [piece.sha, piece.size, piece.offset, piece.data.toString('hex')])).toEqual(last.map(piece => [piece.sha, piece.size, piece.offset, piece.data.toString('hex')]));
  expect(readPieces({ v: 1, requestId: 'move-1', ask: shas })).toEqual({ requestId: 'move-1', ask: shas, pieces: [] });

  const piece = sent.pieces[0];
  expect(refusal(() => readPieces({ ...sent, v: 2 }))).toContain('bot.move.files.v: expected 1');
  expect(refusal(() => readPieces({ ...sent, requestId: '' }))).toContain('bot.move.files.requestId');
  expect(refusal(() => readPieces({ v: 1, requestId: 'move-1', ask: ['../x'] }))).toContain('bot.move.files.ask');
  expect(refusal(() => readPieces({ ...sent, pieces: [] }))).toContain('bot.move.files.pieces: expected 1 to');
  expect(refusal(() => readPieces({ ...sent, pieces: [{ ...piece, sha: 'x' }] }))).toContain('pieces[0].sha');
  expect(refusal(() => readPieces({ ...sent, pieces: [{ ...piece, size: BRAIN_FILE_MAX + 1 }] }))).toContain('pieces[0].size');
  expect(refusal(() => readPieces({ ...sent, pieces: [{ ...piece, offset: piece.size + 1 }] }))).toContain('pieces[0].offset');
  expect(refusal(() => readPieces({ ...sent, pieces: [{ ...piece, data: 'not base64!' }] }))).toContain('pieces[0].data: expected base64');
  expect(refusal(() => readPieces({ ...sent, pieces: [{ ...piece, offset: piece.size - 1 }] }))).toContain('within the blob\'s size');
  const over = packPieces([sha256(big)], blobs, new Map()).map(entry => ({ sha: entry.sha, size: entry.size, offset: entry.offset, data: Buffer.concat([entry.data, Buffer.from('x')]).toString('base64') }));
  expect(refusal(() => readPieces({ v: 1, requestId: 'move-1', pieces: over }))).toContain(`more than ${PIECE_BYTES} bytes in one request`);
});

test('a brain is placed whole or not at all: each file checked against its print, an older folder with files kept aside', () => {
  const root = temp();
  const path = join(root, 'agt_profile_ada', 'brain');
  const logo = binary(2_000);
  const blobs = new Map([[sha256('# Ada\n'), Buffer.from('# Ada\n')], [sha256(logo), logo]]);
  const manifest = { v: 1 as const, files: [{ path: 'AGENTS.md', size: 6, sha: sha256('# Ada\n') }, { path: 'assets/logo.bin', size: 2_000, sha: sha256(logo) }], folders: ['assets', 'runs'] };
  put(join(path, 'MEMORY.md'), 'Left by an earlier mochi of that id.\n');
  placeBrain(root, path, join(root, 'agt_profile_ada', '.brain.1.tmp'), manifest, sha => blobs.get(sha)!);
  expect(readdirSync(path).sort()).toEqual(['AGENTS.md', 'assets', 'runs']);
  const aside = readdirSync(join(root, 'agt_profile_ada')).filter(name => name.startsWith('brain-before-move-'));
  expect(aside).toHaveLength(1);
  expect(readdirSync(join(root, 'agt_profile_ada', aside[0]!))).toEqual(['MEMORY.md']);

  // Bytes that do not make their print, at the sizes listed: the temporary folder goes, the brain stays as it was.
  const other = join(root, 'agt_profile_bob', 'brain');
  expect(refusal(() => placeBrain(root, other, join(root, 'agt_profile_bob', '.brain.2.tmp'), manifest, sha => Buffer.alloc(blobs.get(sha)!.length, 'x')))).toContain('AGENTS.md did not write as it came; nothing of the brain was kept');
  expect(readdirSync(join(root, 'agt_profile_bob'))).toEqual([]);

  // Bytes that make their print but not the size the manifest lists, which the caps and counts read: refused by name the same.
  const short = { ...manifest, files: [manifest.files[0]!, { ...manifest.files[1]!, size: 20 }] };
  expect(refusal(() => placeBrain(root, other, join(root, 'agt_profile_bob', '.brain.3.tmp'), short, sha => blobs.get(sha)!))).toContain('assets/logo.bin: it is 2000 bytes, not the 20 its manifest lists; nothing of the brain was written');
  expect(readdirSync(join(root, 'agt_profile_bob'))).toEqual([]);
});
