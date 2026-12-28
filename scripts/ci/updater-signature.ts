/**
 * Whether the signature beside an updater package is that of this very file.
 * An app refuses its update otherwise, and nothing else shows a package that
 * changed after it was signed: its name, its size and its checksum are right.
 * Each runner that signs asks it of its folder before anything leaves it.
 */
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import conf from '../../apps/shell/src-tauri/tauri.conf.json';

/** The key of this run: the throwaway one of a build that is not published (desktop.yml), or the one that the apps trust. */
export function updaterKey(throwaway = process.env.THROWAWAY_UPDATER_KEY): string {
  return throwaway ? readFileSync(`${throwaway}.pub`, 'utf8') : conf.plugins.updater.pubkey;
}

const lines = (text: string) => Buffer.from(text.trim(), 'base64').toString().split(/\r?\n/);

/** Refuses a file that `<file>.sig` does not sign. Both that and the key are minisign's own text in base64, as Tauri writes them. */
export function requireSigned(file: string, key: string, signature = readFileSync(`${file}.sig`, 'utf8')): void {
  const wrong = (why: string) => new Error(`${basename(file)}: ${why}`);
  const trusted = Buffer.from(lines(key)[1] ?? '', 'base64');
  if (trusted.length !== 42) throw new Error('the updater key: expected a minisign public key in base64');
  const [, first = '', comment = '', last = ''] = lines(signature);
  const signed = Buffer.from(first, 'base64');
  if (signed.length !== 74 || signed.toString('latin1', 0, 2) !== 'ED') throw wrong('expected a prehashed minisign signature');
  if (!signed.subarray(2, 10).equals(trusted.subarray(2, 10))) throw wrong('signed with another key than the one that the apps trust');
  const raw = Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), trusted.subarray(10)]);
  const own = createPublicKey({ key: raw, format: 'der', type: 'spki' });
  const hash = createHash('blake2b512').update(readFileSync(file)).digest();
  if (!verify(null, hash, own, signed.subarray(10))) throw wrong('its signature is of another file, so it changed after it was signed');
  const said = Buffer.from(comment.replace(/^trusted comment: /, ''));
  if (!verify(null, Buffer.concat([signed.subarray(10), said]), own, Buffer.from(last, 'base64'))) throw wrong('the comment of its signature changed');
}

/** Checks every signature of a folder, and gives the packages that they are of. */
export function requireAllSigned(folder: string, key: string): string[] {
  const files = readdirSync(folder).filter((name) => name.endsWith('.sig')).map((name) => name.slice(0, -4)).sort();
  if (!files.length) throw new Error(`${folder}: expected a signed package`);
  for (const file of files) requireSigned(join(folder, file), key);
  return files;
}

if (import.meta.main) {
  const folder = process.argv[2];
  if (!folder) throw new Error('usage: updater-signature.ts <folder of signed packages>');
  for (const file of requireAllSigned(folder, updaterKey())) console.log(`${file}: signed as it is`);
}
