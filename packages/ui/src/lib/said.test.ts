import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from './client';
import { errorText, saidText } from './errors';
import { strings as en } from './strings.en';
import { fr } from './strings.fr';

const core = join(import.meta.dirname, '../../../../crates/core/src');
const sources = readdirSync(core, { recursive: true, encoding: 'utf8' }).filter(file => file.endsWith('.rs'));

/** Every code of the core with the names of what its sentence holds: `{ "says": "limits-http", "name": .. }`. */
function codes(): Map<string, Set<string>> {
  const found = new Map<string, Set<string>>();
  for (const file of sources) {
    for (const [, code, rest] of readFileSync(join(core, file), 'utf8').matchAll(/"says": "([\w-]+)"([^{}]*)/g)) {
      const names = new Set([...rest!.matchAll(/"(\w+)":/g)].map(match => match[1]!));
      const before = found.get(code!);
      found.set(code!, before ? new Set([...before].filter(name => names.has(name))) : names);
    }
  }
  return found;
}

test('every code of the core has words, and no slot the core leaves empty', () => {
  const said = codes();
  expect([...said.keys()].sort()).toEqual(Object.keys(en.said).sort());
  for (const [code, words] of Object.entries<string>(en.said)) {
    for (const [, slot] of words.matchAll(/\{(\w+)\}/g)) expect(said.get(code), `${code} names {${slot}}`).toContain(slot);
  }
});

test('a sentence is said by its code, and stays as the core wrote it without one', () => {
  const refused = new RpcFailure({ code: RpcErrorCode.Refused, message: 'Grok usage returned HTTP 503.', data: { says: 'limits-http', name: 'Grok', status: 503 } });
  expect(errorText(refused)).toBe('Grok answered HTTP 503 when Boite asked for these limits. It asks again within five minutes.');
  expect(saidText('Grok sleeps.', { says: 'limits-asleep' })).toBe('Grok sleeps.');
  expect(saidText('Grok sleeps.', undefined)).toBe('Grok sleeps.');
  expect(fr.said?.['limits-http']).toContain('HTTP {status}');
});
