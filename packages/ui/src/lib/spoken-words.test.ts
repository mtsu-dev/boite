import { expect, test } from 'vitest';
import { SpokenWords, spokenBox, type SpokenBox } from './spoken-words';
import type { EditingHost } from './composer-editing';
import { recordEdit, redoStep, undoStep } from './composer-history';
import type { ComposerState } from './composer-queue';

/** A box with `|` at the caret, or around what is selected. */
function boxOf(marked: string) {
  const [before, middle, after] = marked.split('|') as [string, string, string | undefined];
  const state = { text: marked.replaceAll('|', ''), start: before.length, end: before.length + (after === undefined ? 0 : middle.length), steps: [] as string[] };
  const box: SpokenBox = {
    text: () => state.text, selection: () => ({ start: state.start, end: state.end }),
    write(text, selection, step) { if (step) state.steps.push(state.text); Object.assign(state, { text, ...selection }); },
  };
  return {
    box, state,
    /** What the box shows, `|` at the caret. */
    shows: () => state.text.slice(0, state.start) + (state.start === state.end ? '|' : `|${state.text.slice(state.start, state.end)}|`) + state.text.slice(state.end),
    /** The person replaces a piece of the text with another, or writes at the end. */
    types(piece: string, by: string) {
      const at = piece ? state.text.indexOf(piece) : state.text.length;
      state.text = state.text.slice(0, at) + by + state.text.slice(at + piece.length);
      state.start = state.end = at + by.length;
    },
  };
}

test('the words come at the caret, each hearing in the place of the one before', () => {
  for (const [box, first, then] of [
    ['|', 'deux|', 'deux mots|'],
    ['Voilà|', 'Voilà deux|', 'Voilà deux mots|'],
    ['Voilà |', 'Voilà deux|', 'Voilà deux mots|'],
    ['été|, hiver', 'été deux|, hiver', 'été deux mots|, hiver'],
    ['un |trois', 'un deux| trois', 'un deux mots| trois'],
    ['un |seul| mot', 'un deux| mot', 'un deux mots| mot'],
  ] as const) {
    const { box: spoken, shows, state } = boxOf(box), words = new SpokenWords(spoken), before = state.text;
    expect(words.write('deux')).toBe(true);
    expect(shows()).toBe(first);
    expect(words.write('deux mots')).toBe(true);
    expect(shows()).toBe(then);
    // One step to undo, however many hearings.
    expect(state.steps).toEqual([before]);
    words.discard();
    expect(state.text).toBe(before);
    expect(state.steps).toEqual([before, then.replaceAll('|', '')]);
  }
});

test('what the person writes around the words stays, and so does their caret', () => {
  const { box, state, shows, types } = boxOf('Hello.|'), words = new SpokenWords(box);
  types('', ' And');
  words.write('one');
  expect(shows()).toBe('Hello. And one|');
  types('', ', typed');
  words.write('one two');
  expect(shows()).toBe('Hello. And one two, typed|');
  types('Hello', 'Good evening');
  words.write('one two three');
  expect(shows()).toBe('Good evening|. And one two three, typed');
  state.start = 0; state.end = state.text.length;
  words.write('one');
  expect(shows()).toBe('|Good evening. And one, typed|');
  // Given up, the caret stays with its letters too.
  types('typed', 'by hand');
  words.discard();
  expect(shows()).toBe('Good evening. And, by hand|');
});

test('a caret or a selection inside the words stays there, and so does one that corrects their end', () => {
  const { box, state, shows, types } = boxOf('|'), words = new SpokenWords(box);
  words.write('send it to Jon tonight');
  state.start = 11; state.end = 14;
  words.write('send it to Jon tonight please');
  expect(shows()).toBe('send it to |Jon| tonight please');
  words.write('send it');
  expect(shows()).toBe('send it|');
  words.write('send it to Jon');
  types('Jon', 'Jo');
  expect(words.write('send it to Jon tomorrow')).toBe(false);
  words.write('tomorrow');
  expect(shows()).toBe('send it to Jo| tomorrow');
  types('Jo', 'John');
  words.write('tomorrow at two');
  expect(shows()).toBe('send it to John| tomorrow at two');
});

test('words that are those selected can still be undone, and the name of a picture is never replaced', () => {
  const said = boxOf('|hello|'), words = new SpokenWords(said.box);
  words.write('hello');
  expect(said.shows()).toBe('hello|');
  words.write('hello world');
  expect([said.shows(), said.state.steps]).toEqual(['hello world|', ['hello']]);
  const pictured = boxOf('|See [Image 1]|');
  new SpokenWords(pictured.box).write('the bikes');
  expect(pictured.shows()).toBe('See [Image 1] the bikes|');
});

test('words the person changes are theirs: the next ones come after them', () => {
  const { box, state, types } = boxOf('Say |now'), words = new SpokenWords(box);
  words.write('for two');
  types('for', 'four');
  expect(words.write('for two more')).toBe(false);
  expect(state.text).toBe('Say four two now');
  expect(words.write('ish', true)).toBe(true);
  expect(state.text).toBe('Say four twoish now');
  expect(words.write('more')).toBe(true);
  expect(state.text).toBe('Say four two more now');
  // Escape takes back what is still a hearing, and none of what is the person's.
  words.discard();
  expect(state.text).toBe('Say four two now');
});

test('a box emptied meanwhile takes only what is said next', () => {
  const { box, state } = boxOf('|'), words = new SpokenWords(box);
  words.write('sent already');
  state.text = ''; state.start = state.end = 0;
  expect(words.write('sent already and more')).toBe(false);
  expect(state.text).toBe('');
  words.write('and more');
  expect(state.text).toBe('and more');
});

test('a dictation that says nothing leaves what was undone to be redone', () => {
  const state = { text: 'See [Image 1]', attachments: [] } as unknown as ComposerState;
  const store = { composerStates: { one: state }, editComposerText: (_key: string, text: string) => { state.text = text; } };
  recordEdit(state, 'big', undefined); state.text += ' now';
  state.text = undoStep(state)!.text;
  state.selection = { start: 4, end: 13 };
  new SpokenWords(spokenBox({ store, key: 'one', state, box: undefined, moved() {} } as unknown as EditingHost)).discard();
  expect([state.selection, redoStep(state)?.text]).toEqual([{ start: 13, end: 13 }, 'See [Image 1] now']);
});

test('one undo takes the dictation back, with what was typed while it went on', () => {
  const state = { text: 'Say', attachments: [] } as unknown as ComposerState;
  const store = { composerStates: { one: state }, editComposerText: (_key: string, text: string) => { state.text = text; } };
  const words = new SpokenWords(spokenBox({ store, key: 'one', state, box: undefined, moved() {} } as unknown as EditingHost));
  words.write('one');
  recordEdit(state, 'insert', undefined, 'x'); state.text += ' x';
  words.write('one two');
  expect(state.text).toBe('Say one two x');
  expect(undoStep(state)?.text).toBe('Say');
  expect(undoStep(state)).toBeNull();
});

test('a box is gone with its conversation, not while its machine answers anew on another address', () => {
  const store = { connection: 'ready', composerStates: {} as Record<string, unknown>, rowOf: (id: string) => id === 'kept' ? {} : undefined };
  const gone = (key: string) => spokenBox({ store, key, state: { text: '' }, box: null } as never).gone!();
  expect([gone('kept'), gone('removed')]).toEqual([false, true]);
  store.composerStates.removed = { text: '' };
  expect(gone('removed')).toBe(false);
  store.composerStates = {}; store.connection = 'connecting';
  expect(gone('removed')).toBe(false);
});
