import { expect, test } from 'bun:test';
import { thrown } from '../../packages/core/test/settle.ts';
import { releaseNotes } from './changelog.ts';
import { draftNote } from './version-note.ts';

const tag = 'v2.1.0-nightly.20261211.1';
const subjects = ['fix(activity): put news under the updates', 'test(core): wait for a send'];
const text = {
  en: [{ heading: 'Activity', changes: ['News now sits below finished threads.'] }],
  fr: [{ heading: 'Activité', changes: ['Les nouvelles passent sous les fils terminés.'] }],
};

function response(data: unknown, stop = 'end_turn') {
  return Response.json({ stop_reason: stop, content: [{ type: 'text', text: JSON.stringify(data) }] });
}

test('the build and the updater share one validated note and keep commit links folded', async () => {
  const calls: string[] = [];
  const note = await draftNote(tag, subjects, 'test', 'test-model', (async (_url, init) => {
    calls.push(JSON.parse(String(init?.body)).messages[0].content);
    return response(text);
  }) as typeof fetch);
  expect(calls).toEqual([JSON.stringify([subjects[0]])]);
  expect(note).toEqual({ version: tag.slice(1), at: '2026-12-11', text });
  const commits = [{ subject: subjects[0]!, sha: 'a'.repeat(40) }];
  const page = releaseNotes(commits, 'example/app', tag, 'v1', 'Keep this.', [], note);
  expect(page).toContain('Keep this.');
  expect(page).toContain('### [ ACTIVITY ]\n\n- News now sits below finished threads.');
  expect(page).toMatch(/<details>[^]*fix\(activity\)[^]*<\/details>[^]*Full diff/);
  expect(releaseNotes(commits, 'example/app', 'v2.0.0', 'v1', '', [], note)).not.toContain('### [ ACTIVITY ]');
});

test('missing credentials, internal changes or no useful news produce no card', async () => {
  const never = (async () => { throw new Error('unexpected network call'); }) as typeof fetch;
  expect(await draftNote(tag, subjects, '', 'test', never)).toBeNull();
  expect(await draftNote(tag, subjects.slice(1), 'test', 'test', never)).toBeNull();
  expect(await draftNote(tag, subjects, 'test', 'test', (async () => response({ en: [], fr: [] })) as typeof fetch)).toBeNull();
});

test('partial, malformed and unsafe summaries are rejected before reaching the package', async () => {
  for (const data of [{}, { ...text, fr: [] }, { ...text, fr: [{ heading: 'Fils', changes: ['a', 'b'] }] },
    ...['@mention', 'line\nbreak', '<img>', 'x'.repeat(181)].map(heading => ({ ...text, en: [{ heading, changes: ['change'] }] }))]) {
    expect(await thrown(draftNote(tag, subjects, 'test', 'test', (async () => response(data)) as typeof fetch))).toThrow('invalid bilingual note');
  }
  expect(await thrown(draftNote(tag, subjects, 'test', 'test', (async () => response(text, 'max_tokens')) as typeof fetch))).toThrow('incomplete');
});
