import { afterEach, describe, expect, test } from 'vitest';
import { KEYBINDING_COMMANDS, parseChord } from '@boite/contracts';
import { COMMAND_GROUPS, chordFromEvent, chordFromWheel, chordLabel, chordParts, commandForKey, isMac, matchesChord, matchesWheel, resolveBindings, terminalKey } from './keybindings';
import { setLocaleSetting } from './i18n.svelte';

function key(init: KeyboardEventInit): KeyboardEvent {
  return new KeyboardEvent('keydown', init);
}

describe('the keyboard table', () => {
  test('the defaults stand until the file names a command, and null takes its key away', () => {
    const table = resolveBindings({ 'new-thread': 'mod+shift+n', palette: null });
    const modShiftN = { mod: true, ctrl: false, alt: false, shift: true, meta: false, key: 'n' };
    expect(table['new-thread']).toEqual({ text: 'mod+shift+n', chord: modShiftN, keys: [{ text: 'mod+shift+n', chord: modShiftN }], custom: true });
    expect(table.palette).toEqual({ text: null, chord: null, keys: [], custom: true });
    const modS = { mod: true, ctrl: false, alt: false, shift: false, meta: false, key: 's' };
    expect(table.sidebar).toEqual({ text: 'mod+s', chord: modS, keys: [{ text: 'mod+s', chord: modS }], custom: false });
    expect(table.archive).toEqual({ text: null, chord: null, keys: [], custom: false });
  });

  test('a file entry on keys another command holds is refused and names it, never left to shadow it', () => {
    const table = resolveBindings({ palette: 'mod+p', sidebar: 'mod+p' }, false);
    expect(table.palette).toMatchObject({ text: 'mod+p', custom: true });
    expect(table.palette.refused).toBeUndefined();
    // The later entry keeps its default, so both commands still run.
    expect(table.sidebar).toMatchObject({ text: 'mod+s', custom: true, refused: 'palette', refusedKey: 'mod+p' });
    expect(commandForKey(table, key({ key: 's', ctrlKey: true }), false)).toBe('sidebar');
    // A default holds its keys against an entry, `ctrl` and `mod` alike off a Mac.
    expect(resolveBindings({ pin: 'ctrl+k' }, false).pin).toEqual({ text: null, chord: null, keys: [], custom: true, refused: 'palette', refusedKey: 'ctrl+k' });
    // Keys moved away free them, the way Move it here writes the file.
    expect(resolveBindings({ palette: null, sidebar: 'mod+k' }, false).sidebar.refused).toBeUndefined();
    expect(resolveBindings({ palette: 'mod+s', sidebar: 'mod+k' }, false).sidebar.refused).toBeUndefined();
    // A terminal's command shares the page's keys, as Ctrl+N does.
    expect(resolveBindings({ 'terminal-new': 'mod+shift+t' }, false)['terminal-new'].refused).toBeUndefined();
    for (const mac of [false, true]) expect(Object.values(resolveBindings({}, mac)).filter(entry => entry.refused)).toEqual([]);
  });

  test('a chord matches its exact modifiers, and mod is Ctrl here and Cmd on a Mac', () => {
    const modB = resolveBindings({ sidebar: 'mod+b' }).sidebar.chord!;
    expect(matchesChord(key({ key: 'b', ctrlKey: true }), modB, false)).toBe(true);
    expect(matchesChord(key({ key: 'B', ctrlKey: true }), modB, false)).toBe(true);
    expect(matchesChord(key({ key: 'b', ctrlKey: true, altKey: true }), modB, false)).toBe(false);
    expect(matchesChord(key({ key: 'b', ctrlKey: true, shiftKey: true }), modB, false)).toBe(false);
    expect(matchesChord(key({ key: 'b', metaKey: true }), modB, false)).toBe(false);
    expect(matchesChord(key({ key: 'b', metaKey: true }), modB, true)).toBe(true);
    expect(matchesChord(key({ key: 'b', ctrlKey: true }), modB, true)).toBe(false);
  });

  test('a keydown finds its command, and one the file unbound finds nothing', () => {
    const table = resolveBindings({ palette: null, 'theme-dark': 'mod+shift+d' });
    expect(commandForKey(table, key({ key: 'n', ctrlKey: true }), false)).toBe('new-thread');
    expect(commandForKey(table, key({ key: 'k', ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(table, key({ key: 'D', ctrlKey: true, shiftKey: true }), false)).toBe('theme-dark');
    expect(commandForKey(table, key({ key: ',', ctrlKey: true }), false)).toBe('settings');
    expect(commandForKey(table, key({ key: 'Enter', ctrlKey: true }), false)).toBe('send-and-draft');
    expect(commandForKey(table, key({ key: 'n' }), false)).toBeNull();
  });

  test('in a terminal its own chords come first, T3 Code`s, and elsewhere they are not there', () => {
    const table = resolveBindings({ 'theme-dark': 'mod+shift+d' });
    const ctrl = (k: string, shiftKey = false) => key({ key: k, ctrlKey: true, shiftKey });
    expect(commandForKey(table, ctrl('n'), false, 'terminal')).toBe('terminal-new');
    expect(commandForKey(table, ctrl('d'), false, 'terminal')).toBe('terminal-split');
    expect(commandForKey(table, ctrl('D', true), false, 'terminal')).toBe('terminal-split-vertical');
    expect(commandForKey(table, ctrl('w'), false, 'terminal')).toBe('terminal-close');
    // Out of the terminal the same keys keep the app's commands.
    expect(commandForKey(table, ctrl('n'), false)).toBe('new-thread');
    expect(commandForKey(table, ctrl('D', true), false)).toBe('theme-dark');
    expect(commandForKey(table, ctrl('w'), false)).not.toBe('terminal-close');
    // A terminal key with no terminal command of its own still finds the app's.
    expect(commandForKey(table, key({ key: ',', ctrlKey: true }), false, 'terminal')).toBe('settings');
  });

  test('a command answers to every key of its list, and a refused key leaves the others in place', () => {
    const table = resolveBindings({ palette: ['mod+k', 'mod+alt+k', 'mod+s'] }, false);
    expect(table.palette.keys.map(key => key.text)).toEqual(['mod+k', 'mod+alt+k']);
    expect(table.palette).toMatchObject({ text: 'mod+k', refused: 'sidebar', refusedKey: 'mod+s' });
    expect(commandForKey(table, key({ key: 'k', ctrlKey: true }), false)).toBe('palette');
    expect(commandForKey(table, key({ key: 'k', ctrlKey: true, altKey: true }), false)).toBe('palette');
    expect(commandForKey(table, key({ key: 's', ctrlKey: true }), false)).toBe('sidebar');
  });

  test('a key limited to a terminal works only there, ahead of the keys that work everywhere', () => {
    const table = resolveBindings({ pin: [{ key: 'mod+shift+p', when: 'terminal' }] }, false);
    const ctrlShiftP = key({ key: 'P', ctrlKey: true, shiftKey: true });
    expect(commandForKey(table, ctrlShiftP, false, 'terminal')).toBe('pin');
    expect(commandForKey(table, ctrlShiftP, false)).toBeNull();
    // It meets the terminal's own Ctrl+N there, which held it first; out of a terminal Ctrl+N stays the new thread.
    expect(resolveBindings({ pin: [{ key: 'mod+n', when: 'terminal' }] }, false).pin).toMatchObject({ keys: [], refused: 'terminal-new' });
    expect(commandForKey(table, key({ key: 'n', ctrlKey: true }), false)).toBe('new-thread');
    // Ctrl+J, the way out of a terminal, is never shadowed there.
    expect(resolveBindings({ pin: [{ key: 'mod+j', when: 'terminal' }] }, false).pin.refused).toBe('terminal');
  });

  test('the label the palette and tooltips print is a key that works outside a terminal, none when all are limited to one', () => {
    expect(resolveBindings({ sidebar: [{ key: 'mod+s', when: 'terminal' }] }, false).sidebar).toMatchObject({ text: null, chord: null });
    expect(resolveBindings({ sidebar: [{ key: 'mod+s', when: 'terminal' }, 'mod+alt+s'] }, false).sidebar.text).toBe('mod+alt+s');
    // A terminal's own commands work there only, and print their first key.
    expect(resolveBindings({}, false)['terminal-new'].text).toBe('mod+n');
  });

  test('F2 renames the open thread wherever the keyboard is, but a terminal keeps it', () => {
    const table = resolveBindings({}, false);
    expect(commandForKey(table, key({ key: 'F2' }), false)).toBe('rename');
    expect(commandForKey(table, key({ key: 'F2' }), false, 'terminal')).toBeNull();
  });

  test('a key limited to outside a terminal leaves the press to the shell there', () => {
    const table = resolveBindings({ palette: [{ key: 'mod+k', when: 'outside-terminal' }], 'terminal-find': 'mod+k' }, false);
    expect(table['terminal-find'].refused).toBeUndefined();
    const ctrlK = key({ key: 'k', ctrlKey: true });
    expect(commandForKey(table, ctrlK, false)).toBe('palette');
    expect(commandForKey(table, ctrlK, false, 'terminal')).toBe('terminal-find');
    const shell = resolveBindings({ palette: [{ key: 'mod+k', when: 'outside-terminal' }] }, false);
    expect(commandForKey(shell, ctrlK, false, 'terminal')).toBeNull();
    // Outside a terminal it still meets a key that works everywhere.
    expect(resolveBindings({ pin: [{ key: 'mod+s', when: 'outside-terminal' }] }, false).pin.refused).toBe('sidebar');
    // A tooltip shows a key that works on the page.
    expect(resolveBindings({ pin: [{ key: 'mod+alt+t', when: 'terminal' }, 'mod+alt+p'] }, false).pin.text).toBe('mod+alt+p');
  });

  test('labels read the way the tooltips always did', () => {
    const table = resolveBindings({ trace: 'alt+left', pair: 'f5', rename: 'mod+shift+,' });
    expect(chordLabel(table['new-thread'].chord!, false)).toBe('Ctrl+N');
    expect(chordLabel(table['new-thread'].chord!, true)).toBe('Cmd+N');
    expect(chordLabel(table.panel.chord!, false)).toBe('Ctrl+Alt+B');
    expect(chordLabel(table.panel.chord!, true)).toBe('Option+Cmd+B');
    expect(chordLabel(table.settings.chord!, false)).toBe('Ctrl+,');
    expect(chordLabel(table['send-and-draft'].chord!, false)).toBe('Ctrl+Enter');
    expect(chordLabel(table.trace.chord!, false)).toBe('Alt+Left');
    expect(chordLabel(table.pair.chord!, false)).toBe('F5');
    expect(chordLabel(table.rename.chord!, false)).toBe('Ctrl+Shift+,');
  });

  test('the platform is read from the navigator string', () => {
    expect(isMac('MacIntel')).toBe(true);
    expect(isMac('Win32')).toBe(false);
    expect(isMac('Linux x86_64')).toBe(false);
  });
});

describe('recording a chord on the Keyboard page', () => {
  test('a keydown spells the words of the file, the platform modifier becoming mod', () => {
    expect(chordFromEvent(key({ key: 'K', ctrlKey: true, shiftKey: true }), false)).toBe('mod+shift+k');
    expect(chordFromEvent(key({ key: 'k', metaKey: true }), true)).toBe('mod+k');
    expect(chordFromEvent(key({ key: 'k', ctrlKey: true }), true)).toBe('ctrl+k');
    expect(chordFromEvent(key({ key: 'ArrowUp', altKey: true }), false)).toBe('alt+up');
    expect(chordFromEvent(key({ key: ' ', ctrlKey: true }), false)).toBe('mod+space');
    expect(chordFromEvent(key({ key: '+', ctrlKey: true }), false)).toBe('mod+plus');
    expect(chordFromEvent(key({ key: 'F5' }), false)).toBe('f5');
    // Only modifiers held: the recording waits for the key.
    expect(chordFromEvent(key({ key: 'Control', ctrlKey: true }), false)).toBeNull();
    expect(chordFromEvent(key({ key: 'Shift', shiftKey: true }), false)).toBeNull();
  });

  test('what it records reads back as the same chord, and a bare letter is refused', () => {
    for (const event of [key({ key: 'K', ctrlKey: true, shiftKey: true }), key({ key: 'ArrowLeft', ctrlKey: true, altKey: true }), key({ key: ',', ctrlKey: true })]) {
      const text = chordFromEvent(event, false)!;
      const parsed = parseChord(text);
      expect(parsed.ok).toBe(true);
      if (parsed.ok) expect(matchesChord(event, parsed.chord, false)).toBe(true);
    }
    expect(parseChord(chordFromEvent(key({ key: 'b' }), false)!).ok).toBe(false);
  });

  test('Alt and a digit reach the thread in that row, on a layout where the digit needs Shift too', () => {
    const table = resolveBindings({});
    expect(commandForKey(table, key({ key: '3', code: 'Digit3', altKey: true }), false)).toBe('thread-3');
    // French AZERTY: the top row types `"` without Shift, the code still says Digit3.
    expect(commandForKey(table, key({ key: '"', code: 'Digit3', altKey: true }), false)).toBe('thread-3');
    expect(commandForKey(table, key({ key: '3', code: 'Numpad3', altKey: true }), false)).toBe('thread-3');
    expect(commandForKey(table, key({ key: '"', code: 'Quote', altKey: true }), false)).toBeNull();
    expect(commandForKey(table, key({ key: 't', code: 'KeyT', ctrlKey: true, shiftKey: true }), false)).toBe('reopen-thread');
    expect(commandForKey(table, key({ key: 'f', code: 'KeyF', ctrlKey: true }), false)).toBe('find');
  });

  test('the page draws one cap per key, and every command sits in exactly one section', () => {
    expect(chordParts(resolveBindings({}).tasks.chord!, false)).toEqual(['Ctrl', 'Shift', 'K']);
    expect(chordParts(resolveBindings({}).tasks.chord!, true)).toEqual(['Shift', 'Cmd', 'K']);
    const listed = COMMAND_GROUPS.flatMap((group) => group.commands);
    expect([...listed].sort()).toEqual([...KEYBINDING_COMMANDS].sort());
    expect(new Set(listed).size).toBe(listed.length);
  });
});

describe('the wheel chord', () => {
  afterEach(async () => { await setLocaleSetting('system'); });

  test('the wheel zoom has no chord until the file gives it one', () => {
    expect(resolveBindings({})['zoom-wheel']).toEqual({ text: null, chord: null, keys: [], custom: false });
    expect(resolveBindings({ 'zoom-wheel': 'mod+wheel' })['zoom-wheel'].chord).toEqual({ mod: true, ctrl: false, alt: false, shift: false, meta: false, key: 'wheel' });
    expect(COMMAND_GROUPS.find((group) => group.id === 'general')?.commands).toContain('zoom-wheel');
  });

  test('it reads Ctrl+Wheel, Molette in French', async () => {
    const chord = resolveBindings({ 'zoom-wheel': 'mod+wheel' })['zoom-wheel'].chord!;
    expect(chordLabel(chord, false)).toBe('Ctrl+Wheel');
    expect(chordLabel(chord, true)).toBe('Cmd+Wheel');
    expect(chordParts(resolveBindings({ 'zoom-wheel': 'mod+shift+wheel' })['zoom-wheel'].chord!, false)).toEqual(['Ctrl', 'Shift', 'Wheel']);
    await setLocaleSetting('fr');
    expect(chordLabel(chord, false)).toBe('Ctrl+Molette');
  });

  test('no key fires it, and no wheel fires a key\'s command', () => {
    const table = resolveBindings({ 'zoom-wheel': 'mod+wheel' });
    const chord = table['zoom-wheel'].chord!;
    // Not even a key that would call itself the wheel.
    expect(matchesChord(key({ key: 'Wheel', ctrlKey: true }), chord, false)).toBe(false);
    expect(commandForKey(table, key({ key: 'Wheel', ctrlKey: true }), false)).toBeNull();
    expect(commandForKey(table, key({ key: 'n', ctrlKey: true }), false)).toBe('new-thread');
    expect(matchesWheel({ ctrlKey: true, metaKey: false, altKey: false, shiftKey: false }, table['new-thread'].chord!, false)).toBe(false);
  });

  test('a turn matches its exact modifiers, mod being Ctrl here and Cmd on a Mac', () => {
    const mod = resolveBindings({ 'zoom-wheel': 'mod+wheel' })['zoom-wheel'].chord!;
    const alt = resolveBindings({ 'zoom-wheel': 'alt+wheel' })['zoom-wheel'].chord!;
    const turn = (init: Partial<Record<'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey', boolean>>) => ({ ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...init });
    expect(matchesWheel(turn({ ctrlKey: true }), mod, false)).toBe(true);
    expect(matchesWheel(turn({ ctrlKey: true, altKey: true }), mod, false)).toBe(false);
    expect(matchesWheel(turn({ metaKey: true }), mod, true)).toBe(true);
    expect(matchesWheel(turn({ ctrlKey: true }), mod, true)).toBe(false);
    expect(matchesWheel(turn({ altKey: true }), alt, false)).toBe(true);
    expect(matchesWheel(turn({ ctrlKey: true }), alt, false)).toBe(false);
    expect(matchesWheel(turn({}), mod, false)).toBe(false);
  });

  test('a turn of the wheel spells the words of the file', () => {
    expect(chordFromWheel({ ctrlKey: true, metaKey: false, altKey: false, shiftKey: false }, false)).toBe('mod+wheel');
    expect(chordFromWheel({ ctrlKey: false, metaKey: true, altKey: false, shiftKey: true }, true)).toBe('mod+shift+wheel');
    expect(chordFromWheel({ ctrlKey: false, metaKey: false, altKey: true, shiftKey: false }, false)).toBe('alt+wheel');
    expect(chordFromWheel({ ctrlKey: false, metaKey: false, altKey: false, shiftKey: true }, false)).toBe('shift+wheel');
    expect(parseChord(chordFromWheel({ ctrlKey: false, metaKey: false, altKey: false, shiftKey: true }, false)).ok).toBe(false);
  });
});

describe('the named keys', () => {
  afterEach(async () => { await setLocaleSetting('system'); });

  const label = (text: string) => { const parsed = parseChord(text); if (!parsed.ok) throw new Error(parsed.reason); return chordLabel(parsed.chord, false); };
  test('Enter and Space read in the app language, like Escape', async () => {
    await setLocaleSetting('fr');
    expect(label('mod+enter')).toBe('Ctrl+Entrée');
    expect(label('mod+space')).toBe('Ctrl+Espace');
    await setLocaleSetting('en');
    expect(label('mod+enter')).toBe('Ctrl+Enter');
    expect(label('mod+space')).toBe('Ctrl+Space');
  });
});

test('the keyboard-only moves have free defaults on every platform, none on Super, none on a desktop\'s workspace keys', () => {
  const moves = ['focus-composer', 'region-next', 'region-previous', 'thread-previous', 'thread-next', 'waiting-previous', 'waiting-next', 'project-previous', 'project-next'] as const;
  for (const mac of [false, true]) {
    const table = resolveBindings({}, mac);
    for (const id of moves) {
      const [key] = table[id].keys;
      expect(key, id).toBeDefined();
      expect(key!.chord.meta, id).toBe(false);
      // Ctrl with an arrow moves the caret by word, and GNOME takes Ctrl+Alt with Up or Down for its workspaces.
      if (key!.chord.key.startsWith('arrow')) expect(key!.chord.mod || key!.chord.ctrl, id).toBe(false);
      const others = KEYBINDING_COMMANDS.filter(other => other !== id && table[other].keys.some(bound => chordLabel(bound.chord, mac) === chordLabel(key!.chord, mac)));
      expect(others, id).toEqual([]);
    }
  }
  // A terminal's program keeps every one of these keys: Ctrl+L its clear screen, F6 and Alt with an arrow its own.
  const table = resolveBindings({}, false);
  for (const id of moves) expect(table[id].keys.map(key => key.when), id).toEqual(['outside-terminal']);
  for (const init of [{ key: 'F6' }, { key: 'F6', shiftKey: true }, { key: 'ArrowDown', altKey: true }, { key: 'ArrowUp', altKey: true, shiftKey: true }, { key: 'PageDown', altKey: true, ctrlKey: true }, { key: 'l', ctrlKey: true }]) {
    expect(terminalKey(table, new KeyboardEvent('keydown', init), false).page, init.key).toBeNull();
  }
});

test('Alt with Up or Down walks the conversations, with Shift those waiting for the user', () => {
  const table = resolveBindings({}, false);
  const key = (init: KeyboardEventInit) => commandForKey(table, new KeyboardEvent('keydown', init), false);
  expect(key({ key: 'ArrowDown', altKey: true })).toBe('thread-next');
  expect(key({ key: 'ArrowUp', altKey: true })).toBe('thread-previous');
  expect(key({ key: 'ArrowDown', altKey: true, shiftKey: true })).toBe('waiting-next');
  expect(key({ key: 'ArrowUp', altKey: true, shiftKey: true })).toBe('waiting-previous');
  expect(key({ key: 'PageDown', altKey: true, ctrlKey: true })).toBe('project-next');
  // A terminal's own Ctrl+Up and Ctrl+Down stay its prompts.
  expect(key({ key: 'ArrowUp', ctrlKey: true })).not.toBe('thread-previous');
});
