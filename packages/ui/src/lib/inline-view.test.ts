import { afterEach, expect, test } from 'vitest';
import { placementCodeLines, type Message } from '@boite/contracts';
import { answerPieces, placeViews, placedCaption, placedPath, turnViews, viewAt, viewPart, viewTheme, ViewPlacement } from './inline-view';
import { filesLast } from './message-order';
import { renderMarkdown } from './markdown';
import { ParagraphScan, paragraphBlocks } from './message-display';

let at = 0;
const text = (id: string, turnId: string, role: Message['role'] = 'assistant', body = id): Message =>
  ({ id, threadId: 't', turnId, role, state: 'complete', createdAt: ++at, parts: [{ type: 'text', text: body }] });
const view = (id: string, turnId: string, source: string): Message =>
  ({ id, threadId: 't', turnId, role: 'assistant', state: 'complete', createdAt: ++at, parts: [{ type: 'artifact', id: `a-${id}`, name: source.split('/').at(-1)!, mimeType: 'text/html', bytes: 10, view: { title: id, height: 300, source } }] });
const attached = (id: string, turnId: string, source: string | undefined, name = source?.split('/').at(-1) ?? id): Message =>
  ({ id, threadId: 't', turnId, role: 'assistant', state: 'complete', createdAt: ++at, parts: [{ type: 'file', name, mimeType: 'image/png', data: '', ...(source ? { source } : {}) }] });
const ids = (messages: Message[]) => messages.map((message) => message.id);
const idle: { id: string; status: 'done' }[] = [];
const live = (id: string) => [{ id, status: 'running' as const }, { id: 'another', status: 'done' as const }];

afterEach(() => { document.documentElement.removeAttribute('style'); delete document.documentElement.dataset['motion']; });

test('a view is a message that is nothing but a published page', () => {
  expect(viewPart(view('v', 'turn', 'a.html'))?.view.title).toBe('v');
  expect(viewPart(text('m', 'turn'))).toBeNull();
  const file: Message = { ...view('f', 'turn', 'a.html'), parts: [{ type: 'artifact', id: 'a', name: 'a.html', mimeType: 'text/html', bytes: 10 }] };
  expect(viewPart(file)).toBeNull();
});

test('views are drawn after everything else their turn wrote, in the order they were published', () => {
  const plain = [text('u1', 'one', 'user'), text('a1', 'one')];
  expect(placeViews(plain, idle)).toBe(plain);
  // Published in the middle of the answer: a later part of the same turn was written after it.
  const timeline = [text('u1', 'one', 'user'), text('a1', 'one'), view('v1', 'one', 'orbit.html'), view('v2', 'one', 'bars.html'), text('a2', 'one'), text('u2', 'two', 'user'), text('b1', 'two')];
  expect(ids(placeViews(timeline, idle))).toEqual(['u1', 'a1', 'a2', 'v1', 'v2', 'u2', 'b1']);
});

test('a turn still running shows none of its views: they arrive with the finished answer', () => {
  const timeline = [text('u1', 'one', 'user'), text('a1', 'one'), view('v1', 'one', 'orbit.html'), text('u2', 'two', 'user'), view('v2', 'two', 'bars.html'), text('b1', 'two')];
  expect(ids(placeViews(timeline, live('two')))).toEqual(['u1', 'a1', 'v1', 'u2', 'b1']);
  expect(ids(placeViews(timeline, idle))).toEqual(['u1', 'a1', 'v1', 'u2', 'b1', 'v2']);
});

test('the same file published again in a turn takes the place of the earlier view', () => {
  const timeline = [text('u1', 'one', 'user'), view('v1', 'one', 'views/orbit.html'), view('v2', 'one', 'views/bars.html'), text('a1', 'one'), view('v3', 'one', 'views/orbit.html')];
  expect(ids(placeViews(timeline, idle))).toEqual(['u1', 'a1', 'v3', 'v2']);
  // In another turn it is another view.
  const later = [...timeline, text('u2', 'two', 'user'), text('b1', 'two'), view('v4', 'two', 'views/orbit.html')];
  expect(ids(placeViews(later, idle))).toEqual(['u1', 'a1', 'v3', 'v2', 'u2', 'b1', 'v4']);
});

test('a view whose turn has nothing else loaded keeps its own place', () => {
  const timeline = [view('v0', 'older', 'old.html'), view('v1', 'older', 'old.html'), text('u1', 'one', 'user'), text('a1', 'one')];
  expect(ids(placeViews(timeline, idle))).toEqual(['v1', 'u1', 'a1']);
  expect(ids(placeViews(timeline, live('older')))).toEqual(['u1', 'a1']);
});

test('a CRLF paragraph places its image on the same line as the core', () => {
  const blocks = paragraphBlocks('Above\r\n![](image.png)\r\nBelow', false);
  expect(answerPieces(blocks)?.map(piece => piece.kind)).toEqual(['text', 'view', 'text']);
});

test.each(['Introduction\n\n  ## Tick `', '## Tick `', '> Tick `', '- Tick `', 'Tick | `\n---|---', '$$ ` $$'])(
  'code span matching starts afresh after the Markdown block %s', prefix => {
    const blocks = paragraphBlocks(`${prefix}\nType \`\n![](hidden.png)\n\` here\n![](result.png)`, false);
    expect(answerPieces(blocks)?.flatMap(p => p.kind === 'view' ? [p.path] : [])).toEqual(['result.png']);
  },
);

test('unclosed math openers do not repeatedly scan the rest of the answer', () => {
  const lines = [...Array.from({ length: 256 }, (_, i) => i % 2 ? '$$x' : '\\[x'), '![](result.png)'];
  let reads = 0;
  const input = new Proxy(lines, {
    get(target, key, receiver) {
      if (key === String(lines.length - 1)) reads++;
      return Reflect.get(target, key, receiver);
    },
  });
  expect(placementCodeLines(input).at(-1)).toBe(false);
  expect(reads).toBeLessThan(16);
});

test('a fence marker inside display math cannot invert the next example', () => {
  const text = '$$\na\n~~~+b\n$$\n~~~\n\n![](hidden.png)\n~~~\n\n![](result.png)';
  const scan = new ParagraphScan();
  scan.blocks(text, true);
  for (const blocks of [paragraphBlocks(text, false), scan.blocks(text, false)]) {
    expect(answerPieces(blocks)?.flatMap(p => p.kind === 'view' ? [p.path] : [])).toEqual(['result.png']);
    expect(blocks.map(block => renderMarkdown(block)).join('')).toContain('<code>\n![](hidden.png)</code>');
  }
});

test('an image in a list fence stays code and the next image is placed', () => {
  const example = '- ```md\n  ![](hidden.png)\n  ```';
  const blocks = paragraphBlocks(example + '\n\n![](result.png)', false);
  expect(answerPieces(blocks)?.flatMap(p => p.kind === 'view' ? [p.path] : [])).toEqual(['result.png']);
  expect(renderMarkdown(example)).toContain('<li><pre data-language="md"><code>![](hidden.png)</code></pre></li>');
});

test('multiline code spans keep examples literal without hiding the following result', () => {
  expect(answerPieces(['Type \\``\n![](hidden.png)\n` here'])).toBeNull();
  expect(answerPieces(['Type `\n![end`](hidden.png)'])).toBeNull();
  expect(answerPieces(['Type \\`\n![](visible.png)\n` here'])?.some(p => p.kind === 'view')).toBe(true);
  const blocks = paragraphBlocks('Type `\n![](hidden.png)\n` then ``with `\n![](sample.png)\n`` here.\n![](result.png)', false);
  expect(answerPieces(blocks)?.flatMap(p => p.kind === 'view' ? [p.path] : [])).toEqual(['result.png']);
});

test('a line of its own naming a file as an image places a view, and nothing else does', () => {
  expect(placedPath('![Orbit](.boite/views/orbit.html)')).toBe('.boite/views/orbit.html');
  expect(placedPath('  ![](<views/two words.html>)  ')).toBe('views/two words.html');
  for (const line of ['See ![Orbit](orbit.html)', '![Orbit](orbit.html) here', '[Orbit](orbit.html)', '    ![Orbit](orbit.html)', '![Orbit](two words.html)']) expect(placedPath(line)).toBeNull();
  expect(answerPieces(['Plain.', 'A [link](https://example.com).'])).toBeNull();
  const pieces = answerPieces([
    'Intro.',
    'Above\n![Orbit](orbit.html)\nUnder',
    '```md\n![Shown](code.html)\n```',
    '![Bars](bars.html)',
  ]);
  expect(pieces).toEqual([
    { kind: 'text', key: '0', block: 'Intro.' },
    { kind: 'text', key: '1.0', block: 'Above' },
    { kind: 'view', key: '1.1', path: 'orbit.html', line: '![Orbit](orbit.html)' },
    { kind: 'text', key: '1.2', block: 'Under' },
    // In a fence it is code an answer quotes.
    { kind: 'text', key: '2', block: '```md\n![Shown](code.html)\n```' },
    { kind: 'view', key: '3.1', path: 'bars.html', line: '![Bars](bars.html)' },
  ]);
});

test('a placing line finds its view by the path the command printed, or a longer or shorter one', () => {
  const views = [view('v1', 'one', '.boite/views/orbit.html'), view('v2', 'one', 'notes/orbit.html'), view('v3', 'one', 'bars.html')];
  expect(viewAt(views, '.boite/views/orbit.html')?.id).toBe('v1');
  expect(viewAt(views, './notes/orbit.html')?.id).toBe('v2');
  expect(viewAt(views, '/home/me/project/.boite/views/orbit.html')?.id).toBe('v1');
  expect(viewAt(views, 'orbit.html')?.id).toBe('v1');
  expect(viewAt(views, 'views/bars.html')?.id).toBe('v3');
  expect(viewAt(views, 'my%20bars.html')).toBeNull();
  expect(viewAt(views, 'gone.html')).toBeNull();
});

test('an answer that places a view preserves the indent of a numbered list containing a link', () => {
  const list = '  4. [First](https://example.com)\n\n   - Detail\n\n  1. Second';
  const pieces = answerPieces(paragraphBlocks(`${list}\n\n![Orbit](orbit.html)`, false));
  expect(pieces).toMatchObject([{ kind: 'text', block: list }, { kind: 'view', path: 'orbit.html' }]);
});

test('a view its answer places is drawn there, even while the turn runs, and the others still go after the answer', () => {
  const answer = text('a1', 'one', 'assistant', 'The orbit:\n\n![Orbit](.boite/views/orbit.html)\n\nAnd that is all.\n\n```\n![Bars](bars.html)\n```');
  const timeline = [text('u1', 'one', 'user'), view('v1', 'one', '.boite/views/orbit.html'), view('v2', 'one', 'bars.html'), answer];
  const views = turnViews(timeline);
  expect(views.get('one')?.map((message) => message.id)).toEqual(['v1', 'v2']);
  // The same views keep the same array from one timeline to the next; another publish makes a new one.
  expect(turnViews([...timeline], views).get('one')).toBe(views.get('one'));
  expect(turnViews([...timeline, view('v4', 'one', 'bars.html')], views).get('one')?.map((message) => message.id)).toEqual(['v1', 'v4']);
  expect(ids(placeViews(timeline, idle, views))).toEqual(['u1', 'a1', 'v2']);
  expect(ids(placeViews(timeline, live('one'), views))).toEqual(['u1', 'a1']);
  // A streamed answer grows the same part in place: the line written last still places its page.
  const growing = text('a2', 'two', 'assistant', 'Bars first.');
  const second = [text('u2', 'two', 'user'), view('v3', 'two', 'bars.html'), growing];
  expect(ids(placeViews(second, idle))).toEqual(['u2', 'a2', 'v3']);
  const part = growing.parts[0]!;
  if (part.type === 'text') part.text += '\n\n![Bars](bars.html)';
  expect(ids(placeViews(second, idle))).toEqual(['u2', 'a2']);
  // A view of another turn is not this answer's to place.
  const later = [...timeline, text('u2', 'two', 'user'), text('b1', 'two', 'assistant', '![Bars](bars.html)')];
  expect(ids(placeViews(later, idle))).toEqual(['u1', 'a1', 'v2', 'u2', 'b1']);
});

test('a file `boite attach` sent is drawn where a line of its answer places it, and the others still go after the answer', () => {
  const answer = text('a1', 'one', 'assistant', 'The menu:\n\n![Menu after the fix](captures/menu.png)\n\nThen the rest.');
  const timeline = [text('u1', 'one', 'user'), text('n1', 'one'), attached('f1', 'one', 'captures/menu.png'), attached('f2', 'one', 'captures/game.png'), view('v1', 'one', 'chart.html'), answer];
  const views = turnViews(timeline);
  expect(views.get('one')?.map((message) => message.id)).toEqual(['f1', 'f2', 'v1']);
  // `filesLast` moves the files under the answer; the placed one leaves for its line, the view comes after the files.
  expect(ids(placeViews(filesLast(timeline, idle), idle, views))).toEqual(['u1', 'n1', 'a1', 'f2', 'v1']);
  // While the turn runs an unplaced file stays where it was sent; the placed one is already in the answer.
  expect(ids(placeViews(filesLast(timeline, live('one')), live('one'), views))).toEqual(['u1', 'n1', 'f2', 'a1']);
  const nested = [attached('root', 'one', 'menu.png'), attached('nested', 'one', 'captures/menu.png')];
  expect(viewAt(nested, '/project/captures/menu.png')?.id).toBe('nested');
  expect(viewAt(nested, 'menu.png')?.id).toBe('root');
  expect(viewAt(nested, 'captures/./menu.png')?.id).toBe('nested');
  expect(viewAt(nested, 'captures\\.\\\\menu.png')?.id).toBe('nested');
  expect(viewAt(nested, 'captures/../menu.png')).toBeNull();
  expect(viewAt([nested[0]!], 'captures/menu.png')).toBeNull();
  expect(viewAt([nested[1]!], 'menu.png')?.id).toBe('nested');
  expect(viewAt(views.get('one')!, 'menu.png')?.id).toBe('f1');
  // Attached again, the latest copy is the one placed; the earlier stays a delivery under the answer.
  const again = [...timeline, attached('f3', 'one', 'captures/menu.png')];
  const twice = turnViews(again);
  expect(viewAt(twice.get('one')!, 'captures/menu.png')?.id).toBe('f3');
  expect(ids(placeViews(filesLast(again, idle), idle, twice))).toEqual(['u1', 'n1', 'a1', 'f1', 'f2', 'v1']);
  // A file from an older core has no source: its name still finds it. An upload of the user's is never placed.
  const older = [text('u2', 'two', 'user'), attached('f4', 'two', undefined, 'shot.png'), text('b1', 'two', 'assistant', '![](shot.png)')];
  expect(ids(placeViews(filesLast(older, idle), idle))).toEqual(['u2', 'b1']);
  const upload: Message = { ...attached('f5', 'three', 'shot.png'), role: 'user' };
  expect(turnViews([upload, text('c1', 'three', 'assistant', '![](shot.png)')]).size).toBe(0);
});

test('a placing line finds the file it was printed for: no URL, the path as written first, a page before a file', () => {
  const files = [attached('f1', 'one', 'captures/report copy.png'), attached('f2', 'one', 'captures/report%20copy.png'), attached('f3', 'one', 'captures/report>copy.png'), attached('f4', 'one', 'captures/report%3Ecopy.png'), attached('f5', 'one', 'logs:today.txt')];
  // A picture on the web is the web's, whatever folder its address ends with.
  expect(viewAt(files, 'https://example.test/captures/report copy.png')).toBeNull();
  // The lines the CLI prints (`placeLine`, `%`, `<`, `>` and `:` encoded) each find their own file.
  expect(viewAt(files, placedPath('![](<captures/report copy.png>)')!)?.id).toBe('f1');
  expect(viewAt(files, placedPath('![](captures/report%2520copy.png)')!)?.id).toBe('f2');
  expect(viewAt(files, placedPath('![](captures/report%3Ecopy.png)')!)?.id).toBe('f3');
  expect(viewAt(files, placedPath('![](captures/report%253Ecopy.png)')!)?.id).toBe('f4');
  expect(viewAt(files, placedPath('![](logs%3Atoday.txt)')!)?.id).toBe('f5');
  // A line written by hand with the raw name still finds it when nothing decodes to another file.
  expect(viewAt([files[3]!], 'captures/report%3Ecopy.png')?.id).toBe('f4');
  // A page and a file sent from one path: the line keeps drawing the page.
  expect(viewAt([view('v1', 'one', 'page.html'), attached('f4', 'one', 'page.html')], 'page.html')?.id).toBe('v1');
});

test('a file leaves the timeline only once the paragraph placing it is drawn', () => {
  const writing = (body: string): Message => ({ ...text('a1', 'one', 'assistant', body), state: 'streaming' });
  const timeline = (body: string) => [text('u1', 'one', 'user'), attached('f1', 'one', 'captures/plot.png'), writing(body)];
  const shown = (body: string) => ids(placeViews(filesLast(timeline(body), live('one')), live('one')));
  // The line is written but its paragraph is still open: `Prose` holds it back, so the card stays where it was sent.
  expect(shown('The plot:\n\n![plot](captures/plot.png)\n')).toEqual(['u1', 'f1', 'a1']);
  expect(shown('The plot:\n\n![plot](captures/plot.png)\n\nNext')).toEqual(['u1', 'a1']);
  // A finished plan is drawn by its card, which places nothing: the file stays under it.
  const plan = [text('u2', 'two', 'user'), attached('f2', 'two', 'captures/plot.png'), text('p1', 'two', 'assistant', '# Plan\n\n![plot](captures/plot.png)\n\n1. Ship')];
  expect(ids(placeViews(filesLast(plan, idle), idle))).toEqual(['u2', 'p1', 'f2']);
});

test('a placing line\'s brackets hold the caption drawn under its file', () => {
  expect(placedCaption('![Menu after the fix](captures/menu.png)')).toBe('Menu after the fix');
  expect(placedCaption('  ![](<two words.png>)')).toBe('');
});

test('view placement keeps the window until a streamed line, turn state or publish moves a view', () => {
  const placement = new ViewPlacement();
  const answer = text('a', 'one', 'assistant', 'Chart follows.');
  const timeline = [view('v', 'one', 'chart.html'), answer];
  const initial = placement.build(timeline, idle);
  const part = answer.parts[0]!;
  if (part.type !== 'text') throw new Error('expected text');
  part.text += ' More text.';
  expect(placement.build(timeline, idle)).toBe(initial);
  expect(placement.build(timeline, live('one'))).toEqual([answer]);
  expect(placement.build(timeline, idle)).toEqual(initial);

  part.text += '\n\n![Chart](chart.html)';
  const inline = placement.build(timeline, idle);
  expect(inline).toEqual([answer]);
  expect(inline).not.toBe(initial);
  part.text += '\n\nStill writing.';
  expect(placement.build(timeline, idle)).toBe(inline);
  // A refreshed page with a new object must reach the window too.
  const replacement = { ...answer };
  expect(placement.build([timeline[0]!, replacement], idle)).toEqual([replacement]);
  expect(placement.build([timeline[0]!, replacement], idle)).not.toBe(inline);
  part.text = 'No placement line.';
  const published = view('v-new', 'one', 'chart.html');
  expect(placement.build([...timeline, published], idle)).toEqual([answer, published]);
});

test('a page is handed the tokens this device computes, and the reader\'s motion setting', () => {
  document.documentElement.style.setProperty('--color-foreground', '#ececf1');
  document.documentElement.style.setProperty('--font-sans', "'Inter', sans-serif");
  document.documentElement.style.setProperty('--titlebar', '44px');
  const theme = viewTheme();
  expect(theme.vars).toEqual({ '--color-foreground': '#ececf1', '--font-sans': "'Inter', sans-serif" });
  expect(theme.scheme).toBe('dark');
  expect(theme.reduced).toBeUndefined();
  document.documentElement.dataset['motion'] = 'reduced';
  expect(viewTheme().reduced).toBe(true);
});
