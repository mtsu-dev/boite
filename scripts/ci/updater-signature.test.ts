import { afterAll, expect, test } from 'bun:test';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { requireAllSigned, requireSigned, updaterKey } from './updater-signature';

const room = mkdtempSync(join(tmpdir(), 'boite-signed-'));
afterAll(() => rmSync(room, { recursive: true, force: true }));

/** A key and what signs with it, in the text of `tauri signer`. */
function signer(id: string) {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const raw = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
  const text = (...lines: string[]) => Buffer.from(`${lines.join('\n')}\n`).toString('base64');
  return {
    key: text('untrusted comment: minisign public key', Buffer.concat([Buffer.from(`Ed${id}`), raw]).toString('base64')),
    sign(content: string, comment = 'timestamp:1') {
      const own = sign(null, createHash('blake2b512').update(content).digest(), privateKey);
      const all = sign(null, Buffer.concat([own, Buffer.from(comment)]), privateKey);
      return text('untrusted comment: signature', Buffer.concat([Buffer.from(`ED${id}`), own]).toString('base64'),
        `trusted comment: ${comment}`, all.toString('base64'));
    },
  };
}

test('a package is refused when its signature is of another file, of another key or of another comment', () => {
  const [ours, other] = [signer('12345678'), signer('87654321')];
  const file = join(room, 'Boite_2.0.0_amd64.deb');
  writeFileSync(file, 'the package');
  writeFileSync(`${file}.sig`, ours.sign('the package'));
  expect(() => requireSigned(file, ours.key)).not.toThrow();
  expect(() => requireSigned(file, other.key)).toThrow('Boite_2.0.0_amd64.deb: signed with another key');
  expect(() => requireSigned(file, ours.key, 'c2lnbmF0dXJl')).toThrow('expected a prehashed minisign signature');
  const said = Buffer.from(ours.sign('the package'), 'base64').toString().replace('timestamp:1', 'timestamp:2');
  expect(() => requireSigned(file, ours.key, Buffer.from(said).toString('base64'))).toThrow('comment');
  expect(requireAllSigned(room, ours.key)).toEqual(['Boite_2.0.0_amd64.deb']);
  writeFileSync(file, 'the package, made again');
  expect(() => requireAllSigned(room, ours.key)).toThrow('it changed after it was signed');
  rmSync(`${file}.sig`);
  expect(() => requireAllSigned(room, ours.key)).toThrow('expected a signed package');
});

test('a published package is checked with the key that the apps trust', () => {
  expect(() => requireSigned(import.meta.path, updaterKey(''), signer('12345678').sign(''))).toThrow('another key');
});
