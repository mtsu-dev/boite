import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { parseChord, parseChordFor } from '@boite/contracts';
import { Core } from '../src/core.ts';
import { newToken } from '../src/ids.ts';
import { readKeybindings } from '../src/keybindings.ts';
import { removeDir, startTestCore } from './harness.ts';
import type { TestCore } from './harness.ts';
import type { CoreClient } from '../src/client.ts';
import { thrown } from './settle.ts';

let harness: TestCore;
let client: CoreClient;

beforeEach(async () => {
  harness = await startTestCore();
  client = await harness.connect();
});

afterEach(async () => {
  await harness.stop();
});

describe('the chord grammar', () => {
  test('reads modifiers in any order, named keys, and a bare function key', () => {
    expect(parseChord('mod+shift+K')).toEqual({ ok: true, chord: { mod: true, ctrl: false, alt: false, shift: true, meta: false, key: 'k' } });
    expect(parseChord('Shift + Ctrl + Enter')).toEqual({ ok: true, chord: { mod: false, ctrl: true, alt: false, shift: true, meta: false, key: 'enter' } });
    expect(parseChord('alt+up')).toEqual({ ok: true, chord: { mod: false, ctrl: false, alt: true, shift: false, meta: false, key: 'arrowup' } });
    expect(parseChord('mod+,')).toEqual({ ok: true, chord: { mod: true, ctrl: false, alt: false, shift: false, meta: false, key: ',' } });
    expect(parseChord('mod++')).toEqual({ ok: true, chord: { mod: true, ctrl: false, alt: false, shift: false, meta: false, key: '+' } });
    expect(parseChord('f5')).toEqual({ ok: true, chord: { mod: false, ctrl: false, alt: false, shift: false, meta: false, key: 'f5' } });
  });

  test('refuses typing, a missing key, an unknown key and a doubled modifier, each by name', () => {
    expect(parseChord('b')).toEqual({ ok: false, reason: '"b" has no modifier: a chord needs mod, ctrl, alt or meta before its key' });
    expect(parseChord('shift+b')).toEqual({ ok: false, reason: '"shift+b" has no modifier: a chord needs mod, ctrl, alt or meta before its key' });
    expect(parseChord('mod+')).toEqual({ ok: false, reason: '"mod+" names no key' });
    expect(parseChord('mod+shift')).toEqual({ ok: false, reason: '"mod+shift" ends on a modifier and names no key' });
    expect(parseChord('mod+mod+k')).toEqual({ ok: false, reason: '"mod+mod+k" names mod twice' });
    expect(parseChord('k+mod')).toEqual({ ok: false, reason: '"k+mod" has "k" where a modifier was expected (mod, ctrl, alt, shift, meta)' });
    const unknown = parseChord('mod+banana');
    expect(unknown.ok).toBe(false);
    if (!unknown.ok) expect(unknown.reason).toStartWith('"mod+banana" has an unknown key "banana"');
  });

  test('the wheel ends a chord with a modifier, never bare or with Shift alone', () => {
    expect(parseChord('mod+wheel')).toEqual({ ok: true, chord: { mod: true, ctrl: false, alt: false, shift: false, meta: false, key: 'wheel' } });
    expect(parseChord('Alt+Wheel')).toEqual({ ok: true, chord: { mod: false, ctrl: false, alt: true, shift: false, meta: false, key: 'wheel' } });
    expect(parseChord('mod+shift+wheel')).toEqual({ ok: true, chord: { mod: true, ctrl: false, alt: false, shift: true, meta: false, key: 'wheel' } });
    expect(parseChord('wheel')).toEqual({ ok: false, reason: '"wheel" has no modifier: the wheel needs mod, ctrl, alt or meta with it, or it only scrolls' });
    expect(parseChord('shift+wheel')).toEqual({ ok: false, reason: '"shift+wheel" has no modifier: the wheel needs mod, ctrl, alt or meta with it, or it only scrolls' });
    expect(parseChord('wheel+mod')).toEqual({ ok: false, reason: '"wheel+mod" has "wheel" where a modifier was expected (mod, ctrl, alt, shift, meta)' });
  });

  test('the wheel binds only the wheel\'s command, and that command only the wheel', () => {
    expect(parseChordFor('zoom-wheel', 'mod+wheel')).toEqual(parseChord('mod+wheel'));
    expect(parseChordFor('new-thread', 'mod+n')).toEqual(parseChord('mod+n'));
    expect(parseChordFor('zoom-wheel', 'mod+k')).toEqual({ ok: false, reason: '"mod+k" is a key, and zoom-wheel runs on the wheel: give it a chord ending on wheel, like mod+wheel' });
    expect(parseChordFor('new-thread', 'mod+wheel')).toEqual({ ok: false, reason: '"mod+wheel" is the wheel, which only zoom-wheel takes: new-thread needs a key' });
    // The grammar's own refusal comes first.
    expect(parseChordFor('zoom-wheel', 'wheel')).toEqual(parseChord('wheel'));
  });

  test('the desktop app keeps its quit and zoom keys: no command takes them', () => {
    expect(parseChordFor('new-thread', 'mod+q')).toEqual({ ok: false, reason: '"mod+q" is the desktop app\'s own quit key and cannot be given to a command' });
    expect(parseChordFor('new-thread', 'Ctrl+Q').ok).toBe(false);
    expect(parseChordFor('pin', 'mod+=')).toEqual({ ok: false, reason: '"mod+=" is the desktop app\'s own zoom key and cannot be given to a command' });
    expect(parseChordFor('pin', 'mod+shift+plus').ok).toBe(false);
    expect(parseChordFor('pin', 'mod+-').ok).toBe(false);
    expect(parseChordFor('pin', 'mod+0').ok).toBe(false);
    // Other chords on the same keys stay free.
    expect(parseChordFor('new-thread', 'mod+shift+q').ok).toBe(true);
    expect(parseChordFor('new-thread', 'mod+alt+q').ok).toBe(true);
    expect(parseChordFor('new-thread', 'alt+0').ok).toBe(true);
  });
});

describe('the keybindings file', () => {
  test('a missing file is no binding and no error, and the path names the data directory', async () => {
    const result = await client.call('keybindings.get', {});
    expect(result).toEqual({ path: join(harness.dataDir, 'keybindings.json'), bindings: {}, errors: [] });
  });

  test('each bad entry is refused by name while the good ones apply', () => {
    const result = readKeybindings('x', JSON.stringify({
      'new-thread': 'Mod+Shift+N',
      palette: null,
      nope: 'mod+x',
      sidebar: 'b',
      settings: 12,
      'zoom-wheel': 'Mod+Wheel',
      pin: 'mod+wheel',
    }));
    expect(result.bindings).toEqual({ 'new-thread': 'mod+shift+n', palette: null, 'zoom-wheel': 'mod+wheel' });
    expect(result.errors).toEqual([
      'keybindings.json: "nope" is not a command Boite has (the Keyboard settings list them)',
      'keybindings.json: "sidebar": "b" has no modifier: a chord needs mod, ctrl, alt or meta before its key',
      'keybindings.json: "settings": expected a chord string like mod+shift+k, a list of chords, or null to unbind it',
      'keybindings.json: "pin": "mod+wheel" is the wheel, which only zoom-wheel takes: pin needs a key',
    ]);
    expect(readKeybindings('x', JSON.stringify({ 'zoom-wheel': 'alt+z' })).errors).toEqual([
      'keybindings.json: "zoom-wheel": "alt+z" is a key, and zoom-wheel runs on the wheel: give it a chord ending on wheel, like mod+wheel',
    ]);
    expect(readKeybindings('x', '[1]').errors).toEqual([
      'keybindings.json: expected an object of command ids to chords, like {"new-thread": "mod+shift+n"}',
    ]);
    const broken = readKeybindings('x', '{"new-thread": ');
    expect(broken.bindings).toEqual({});
    expect(broken.errors).toHaveLength(1);
    expect(broken.errors[0]).toStartWith('keybindings.json: not valid JSON (');
  });

  test('a command takes several keys, each maybe limited to a terminal or to the rest of the app', () => {
    const result = readKeybindings('x', JSON.stringify({
      palette: ['Mod+K', { key: 'mod+p', when: 'outside-terminal' }],
      sidebar: [{ key: 'mod+alt+s', when: 'terminal' }],
      pin: ['mod+alt+p'],
      rename: [],
      archive: [{ key: 'mod+alt+a' }],
    }));
    expect(result.errors).toEqual([]);
    // Each in its shortest form: one key that applies everywhere is a plain chord, no key at all is null.
    expect(result.bindings).toEqual({
      palette: ['mod+k', { key: 'mod+p', when: 'outside-terminal' }],
      sidebar: [{ key: 'mod+alt+s', when: 'terminal' }],
      pin: 'mod+alt+p',
      rename: null,
      archive: 'mod+alt+a',
    });
  });

  test('a list with a bad key is refused whole, naming the key and what was expected', () => {
    const errors = readKeybindings('x', JSON.stringify({
      palette: ['mod+k', 'k'],
      sidebar: [{ key: 'mod+alt+s', when: 'editor' }],
      pin: [{ key: 'mod+alt+p', scope: 'terminal' }],
      rename: [12],
      archive: ['mod+alt+a', 'Mod+Alt+A'],
      'terminal-new': [{ key: 'mod+alt+n', when: 'terminal' }],
      'zoom-wheel': ['mod+wheel', 'alt+wheel'],
      settings: { key: 'mod+,' },
    })).errors;
    expect(errors).toEqual([
      'keybindings.json: "palette": key 2: "k" has no modifier: a chord needs mod, ctrl, alt or meta before its key',
      'keybindings.json: "sidebar": key 1 has "when": "editor", expected "terminal" or "outside-terminal"',
      'keybindings.json: "pin": key 1 has "scope", which is not a field of a key (key, when)',
      'keybindings.json: "rename": key 1 must be a chord string like mod+shift+k, or {"key": "mod+shift+k", "when": "terminal"}',
      'keybindings.json: "archive": key 2 repeats "mod+alt+a"',
      'keybindings.json: "terminal-new": key 1 has "when", and terminal-new already applies in a terminal only',
      'keybindings.json: "zoom-wheel": zoom-wheel takes one wheel chord, not 2',
      'keybindings.json: "settings": expected a chord string like mod+shift+k, a list of chords, or null to unbind it',
    ]);
  });

  test('the settings page writes a list of keys and reads it back', async () => {
    const path = join(harness.dataDir, 'keybindings.json');
    const set = await client.call('keybindings.set', { command: 'palette', chord: ['mod+k', { key: 'Mod+Shift+P', when: 'terminal' }] });
    expect(set.bindings.palette).toEqual(['mod+k', { key: 'mod+shift+p', when: 'terminal' }]);
    expect(JSON.parse(readFileSync(path, 'utf8'))).toEqual({ palette: ['mod+k', { key: 'mod+shift+p', when: 'terminal' }] });
    // One key left that applies everywhere is written as the plain chord an older client reads.
    expect((await client.call('keybindings.set', { command: 'palette', chord: [{ key: 'mod+alt+k' }] })).bindings.palette).toBe('mod+alt+k');
    expect(await thrown(client.call('keybindings.set', { command: 'palette', chord: ['mod+k', { key: 'mod+p', when: 'nowhere' as 'terminal' }] }))).toThrow(
      'chord: key 2 has "when": "nowhere", expected "terminal" or "outside-terminal"',
    );
    expect(JSON.parse(readFileSync(path, 'utf8'))).toEqual({ palette: 'mod+alt+k' });
  });

  test('a file written, rewritten and deleted while the core runs is read each time and announced', async () => {
    const path = join(harness.dataDir, 'keybindings.json');
    const logs: string[] = [];
    client.on('core.log', (entry) => logs.push(`${entry.level} ${entry.message}`));

    const written = client.next('keybindings.updated', (payload) => payload.bindings['new-thread'] === 'mod+shift+n');
    writeFileSync(path, JSON.stringify({ 'new-thread': 'mod+shift+n', nope: 'mod+x' }));
    const first = await written;
    expect(first).toEqual({
      path,
      bindings: { 'new-thread': 'mod+shift+n' },
      errors: ['keybindings.json: "nope" is not a command Boite has (the Keyboard settings list them)'],
    });
    expect(await client.call('keybindings.get', {})).toEqual(first);
    expect(logs).toContain('warn keybindings.json: "nope" is not a command Boite has (the Keyboard settings list them)');

    const rewritten = client.next('keybindings.updated', (payload) => payload.bindings.palette === null);
    writeFileSync(path, JSON.stringify({ palette: null }));
    expect((await rewritten).bindings).toEqual({ palette: null });

    const removed = client.next('keybindings.updated', (payload) => Object.keys(payload.bindings).length === 0);
    rmSync(path);
    expect(await removed).toEqual({ path, bindings: {}, errors: [] });
  });

  test('the settings page writes one entry at a time and keeps what the user wrote by hand', async () => {
    const path = join(harness.dataDir, 'keybindings.json');
    writeFileSync(path, JSON.stringify({ palette: 'mod+p', nope: 'mod+x' }));
    await client.next('keybindings.updated', (payload) => payload.bindings.palette === 'mod+p');

    const set = await client.call('keybindings.set', { command: 'new-thread', chord: 'Mod+Shift+N' });
    expect(set.bindings).toEqual({ palette: 'mod+p', 'new-thread': 'mod+shift+n' });
    expect(JSON.parse(readFileSync(path, 'utf8'))).toEqual({ palette: 'mod+p', nope: 'mod+x', 'new-thread': 'mod+shift+n' });

    const unbound = await client.call('keybindings.set', { command: 'sidebar', chord: null });
    expect(unbound.bindings.sidebar).toBeNull();

    const one = await client.call('keybindings.reset', { command: 'palette' });
    expect(one.bindings).toEqual({ 'new-thread': 'mod+shift+n', sidebar: null });
    expect(await client.call('keybindings.get', {})).toEqual(one);

    // Every command entry goes; an entry that is no command stays for its owner to read.
    const all = await client.call('keybindings.reset', {});
    expect(all.bindings).toEqual({});
    expect(JSON.parse(readFileSync(path, 'utf8'))).toEqual({ nope: 'mod+x' });
    rmSync(path);
    await client.next('keybindings.updated', (payload) => payload.errors.length === 0);
    await client.call('keybindings.set', { command: 'pin', chord: 'mod+alt+p' });
    expect((await client.call('keybindings.reset', {})).bindings).toEqual({});
    expect(existsSync(path)).toBe(false);
  });

  test('a chord it cannot read and a file that is not JSON are refused, the file untouched', async () => {
    expect(await thrown(client.call('keybindings.set', { command: 'pin', chord: 'p' }))).toThrow(
      'chord: "p" has no modifier: a chord needs mod, ctrl, alt or meta before its key',
    );
    expect(await thrown(client.call('keybindings.set', { command: 'nope' as 'pin', chord: 'mod+p' }))).toThrow('command: "nope" is not a command Boite has');
    expect(await thrown(client.call('keybindings.set', { command: 'new-thread', chord: 'mod+wheel' }))).toThrow(
      'chord: "mod+wheel" is the wheel, which only zoom-wheel takes: new-thread needs a key',
    );
    expect(await thrown(client.call('keybindings.set', { command: 'zoom-wheel', chord: 'mod+z' }))).toThrow(
      'chord: "mod+z" is a key, and zoom-wheel runs on the wheel: give it a chord ending on wheel, like mod+wheel',
    );
    expect(await thrown(client.call('keybindings.set', { command: 'zoom-wheel', chord: 'shift+wheel' }))).toThrow('chord: "shift+wheel" has no modifier');
    expect((await client.call('keybindings.set', { command: 'zoom-wheel', chord: 'Alt+Wheel' })).bindings['zoom-wheel']).toBe('alt+wheel');
    expect((await client.call('keybindings.set', { command: 'zoom-wheel', chord: null })).bindings['zoom-wheel']).toBeNull();
    const path = join(harness.dataDir, 'keybindings.json');
    writeFileSync(path, '{"pin": ');
    expect(await thrown(client.call('keybindings.set', { command: 'pin', chord: 'mod+p' }))).toThrow('keybindings.json: not valid JSON');
    expect(readFileSync(path, 'utf8')).toBe('{"pin": ');
  });

  test('a file present at start is read before any client connects', async () => {
    const dataDir = mkdtempSync(join(tmpdir(), 'boite-keys-'));
    writeFileSync(join(dataDir, 'keybindings.json'), JSON.stringify({ sidebar: 'mod+alt+s', pin: 'p' }));
    const core = new Core({ dataDir, token: newToken() });
    try {
      expect(core.keybindings.get()).toEqual({
        path: join(dataDir, 'keybindings.json'),
        bindings: { sidebar: 'mod+alt+s' },
        errors: ['keybindings.json: "pin": "p" has no modifier: a chord needs mod, ctrl, alt or meta before its key'],
      });
    } finally {
      await core.close();
      await removeDir(dataDir);
    }
  });
});
