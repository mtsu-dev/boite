import { expect, test } from 'bun:test';
import { thrown } from '../../packages/core/test/settle.ts';
import { releaseNotes } from './changelog.ts';
import { draftNote } from './version-note.ts';

const tag = 'v2.1.0-nightly.20261211.1';
const subjects = ['fix(activity): put news under the updates', 'test(core): wait for a send'];
const text = {
  en: [{ heading: 'Activity', changes: ['News now sits below finished threads.'] }],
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

test('one bounded request keeps recent unique subjects, including escaped and multibyte text', async () => {
  const many = Array.from({ length: 1_000 }, (_, i) => `feat: ${i} ${'é"語'.repeat(65)}`);
  const calls: { model: string; max_tokens: number; output_config: { effort: string }; messages: { content: string }[] }[] = [];
  await draftNote(tag, [subjects[0]!, subjects[0]!, ...many], 'test', undefined, (async (_url, init) => {
    calls.push(JSON.parse(String(init?.body)));
    return response(text);
  }) as typeof fetch);
  expect(calls).toHaveLength(1);
  const request = calls[0]!;
  expect(request.model).toBe('claude-haiku-5-5');
  expect(request.max_tokens).toBe(1536);
  expect(request.output_config.effort).toBe('low');
  const content = request.messages[0]!.content;
  expect(Buffer.byteLength(content)).toBeLessThanOrEqual(16_384);
  const sent = JSON.parse(content);
  expect(sent.slice(0, 3)).toEqual([subjects[0], many[0], many[1]]);
  expect(sent).not.toContain(many.at(-1));
});

test('missing credentials, internal changes or no useful news produce no card', async () => {
  const never = (async () => { throw new Error('unexpected network call'); }) as typeof fetch;
  expect(await draftNote(tag, subjects, '', 'test', never)).toBeNull();
  expect(await draftNote(tag, subjects.slice(1), 'test', 'test', never)).toBeNull();
  expect(await draftNote(tag, subjects, 'test', 'test', (async () => response({ en: [] })) as typeof fetch)).toBeNull();
});

test('partial, malformed and unsafe summaries are rejected before reaching the package', async () => {
  for (const data of [{}, { fr: text.en }, { en: [{ heading: 'Threads', changes: [] }] },
    ...['@mention', 'line\nbreak', '<img>', 'x'.repeat(181)].map(heading => ({ ...text, en: [{ heading, changes: ['change'] }] }))]) {
    expect(await thrown(draftNote(tag, subjects, 'test', 'test', (async () => response(data)) as typeof fetch))).toThrow('invalid English note');
  }
  expect(await thrown(draftNote(tag, subjects, 'test', 'test', (async () => response(text, 'max_tokens')) as typeof fetch))).toThrow('incomplete');
});
