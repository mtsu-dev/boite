import { expect, test } from 'vitest';
import { parseChordFor, type KeybindingCommand } from '@boite/contracts';
import { explainKeybindingError, refusedKeys } from './keybinding-problems';
import { setLocaleSetting } from './i18n.svelte';

/** Use the shared chord parser with the file and command prefix supplied by the core. */
function refusal(command: KeybindingCommand, chord: string): string {
  const result = parseChordFor(command, chord);
  if (result.ok) throw new Error(`Expected ${chord} to be refused`);
  return `keybindings.json: "${command}": ${result.reason}`;
}

test('each line the core refuses names its command, the keys the file asked for and the reason in words', () => {
  const lines = [
    refusal('trace', 't'),
    refusal('palette', 'mod+mod+k'),
    refusal('pin', 'k+mod'),
    refusal('new-thread', 'mod+shift'),
    refusal('find', 'mod+bogus'),
    refusal('zoom-wheel', 'mod+k'),
    refusal('stash', 'mod+wheel'),
    'keybindings.json: "copy" is not a command Boite has (the Keyboard settings list them)',
    'keybindings.json: "copy-answer" must be a chord string like mod+shift+k, or null to unbind it',
    refusal('trace', ''),
    refusal('palette', '+')
  ];
  const told = lines.map((line) => explainKeybindingError(line, false));
  expect(told.map(({ kind, command, keys }) => [kind, command, keys])).toEqual([
    ['modifier', 'trace', ['T']],
    ['twice', 'palette', ['Ctrl', 'Ctrl', 'K']],
    ['misplaced', 'pin', ['K', 'Ctrl']],
    ['no-key', 'new-thread', ['Ctrl', 'Shift']],
    ['unknown-key', 'find', ['Ctrl', 'BOGUS']],
    ['wheel-only', 'zoom-wheel', ['Ctrl', 'K']],
    ['key-only', 'stash', ['Ctrl', 'Wheel']],
    ['unknown-command', null, null],
    ['not-chord', 'copy-answer', null],
    ['no-key', 'trace', null],
    ['misplaced', 'palette', ['+']]
  ]);
  // Every reason is the page's, none is the core's English line.
  for (const line of told) expect(line.reason).not.toContain('keybindings.json');
  expect(told[0]!.reason).toBe('Hold Ctrl, Alt or Win with the key. A key alone, or with Shift only, is typing.');
  expect(told[7]!.reason).toBe('"copy" is not a Boite command.');
});

test('a file the core cannot read is told as the whole file, with nothing to record', () => {
  const line = 'keybindings.json: not valid JSON (unexpected character)';
  expect(explainKeybindingError(line)).toMatchObject({ kind: 'not-json', command: null, keys: null, reason: 'The file is not valid JSON, so none of its lines apply.' });
  expect(explainKeybindingError('keybindings.json: something new').kind).toBe('other');
  expect(explainKeybindingError('keybindings.json: something new').reason).toBe('keybindings.json: something new');
});

test('the reason follows the app language, and mod reads as the Mac names it there', async () => {
  const line = refusal('trace', 't');
  await setLocaleSetting('fr');
  try {
    expect(explainKeybindingError(line).reason).toBe("Tenez Ctrl, Alt ou Win avec la touche. Une touche seule, ou avec Maj seulement, sert à taper du texte.");
  } finally { await setLocaleSetting('en'); }
  expect(refusedKeys('mod+alt+k', true)).toEqual(['Cmd', 'Option', 'K']);
  expect(refusedKeys('mod+shift++', false)).toEqual(['Ctrl', 'Shift', '+']);
});
