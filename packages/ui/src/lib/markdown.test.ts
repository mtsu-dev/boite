import { WORKER_IDLE_MS } from './worker-idle';
import { describe, expect, test, vi } from 'vitest';
import { headingAt, renderBlock, renderMarkdown } from './markdown';
import { fileLinkHtml } from './file-links';

describe('renderMarkdown', () => {
  test('emphasis spans links and keeps formatting inside their labels', () => {
    const html = renderMarkdown("Claude uses **its own directory: [Anthropic Directory](https://example.test/directory)**.", true);
    expect(html).toBe('<p>Claude uses <strong>its own directory: <a href="https://example.test/directory" target="_blank" rel="noopener noreferrer">Anthropic Directory</a></strong>.</p>');
    for (const rich of [false, true]) {
      expect(renderMarkdown('[**bold** and *italic*](https://example.test/a_(b) "Docs")', rich)).toBe('<p><a href="https://example.test/a_(b)" target="_blank" rel="noopener noreferrer" title="Docs"><strong>bold</strong> and <em>italic</em></a></p>');
      // `$` patterns in a title are text: one would paste the tag, quotes and all, into the attribute.
      expect(renderMarkdown('[x](https://example.test/a "$` $& $\'")', rich)).toBe('<p><a href="https://example.test/a" target="_blank" rel="noopener noreferrer" title="$` $&amp; $\'">x</a></p>');
    }
    expect(renderMarkdown('**Read [source](src/main.ts:4) and `docs/a.md`**', true)).toBe(`<p><strong>Read ${fileLinkHtml('source', 'src/main.ts:4', 'src/main.ts', 4)} and <code>${fileLinkHtml('docs/a.md', 'docs/a.md', 'docs/a.md', undefined)}</code></strong></p>`);
  });

  test('CommonMark inline syntax handles nested emphasis, escapes, entities and hard breaks', () => {
    expect(renderMarkdown('***both*** __bold__ _italic_ **bold *nested*** foo_bar_baz')).toBe('<p><em><strong>both</strong></em> <strong>bold</strong> <em>italic</em> <strong>bold <em>nested</em></strong> foo_bar_baz</p>');
    expect(renderMarkdown(String.raw`\*literal\* and &amp; &lt;b&gt;`)).toBe('<p>*literal* and &amp; &lt;b&gt;</p>');
    expect(renderMarkdown('first  \nsecond\\\nthird')).toBe('<p>first<br>second<br>third</p>');
  });

  test('automatic web links keep URL punctuation and never nest inside explicit links', () => {
    expect(renderMarkdown('https://example.test/a*b*c', true)).toBe('<p><a href="https://example.test/a*b*c" target="_blank" rel="noopener noreferrer">https://example.test/a*b*c</a></p>');
    expect(renderMarkdown('**https://example.test/a_b?q=x_y**', true)).toBe('<p><strong><a href="https://example.test/a_b?q=x_y" target="_blank" rel="noopener noreferrer">https://example.test/a_b?q=x_y</a></strong></p>');
    expect(renderMarkdown('[https://example.test/ `src/a.ts`](https://example.test/page)', true)).toBe('<p><a href="https://example.test/page" target="_blank" rel="noopener noreferrer">https://example.test/ <code>src/a.ts</code></a></p>');
  });

  test('a Steam game link opens in both renderings, bold, autolinked or bare', () => {
    const steam = (label: string) => `<a href="steam://run/480">${label}</a>`;
    for (const rich of [false, true]) {
      expect(renderMarkdown('**[Launch the demo](steam://run/480)**', rich)).toBe(`<p><strong>${steam('Launch the demo')}</strong></p>`);
      // A path in the label stays the label: one link, never a file link nested in it.
      expect(renderMarkdown('[`src/main.ts`](steam://run/480)', rich)).toBe(`<p>${steam('<code>src/main.ts</code>')}</p>`);
      expect(renderMarkdown('<steam://run/480>', rich)).toBe(`<p>${steam('steam://run/480')}</p>`);
      // Launch arguments are refused: the markdown stays text.
      expect(renderMarkdown('[x](steam://run/480//-dev)', rich)).toBe('<p>[x](steam://run/480//-dev)</p>');
    }
    expect(renderMarkdown('Play: steam://run/480 now', true)).toBe(`<p>Play: ${steam('steam://run/480')} now</p>`);
  });

  test('plain prose links bare web addresses, so their marks are never emphasis', () => {
    expect(renderMarkdown('see https://example.test/a_b*c*d.')).toBe('<p>see <a href="https://example.test/a_b*c*d" target="_blank" rel="noopener noreferrer">https://example.test/a_b*c*d</a>.</p>');
  });

  test('a <br> breaks a line, in a table cell too, while other tags stay text', () => {
    expect(renderMarkdown('| a |\n|---|\n| 1<br>2<br/>3 <BR /> 4 |')).toContain('<td>1<br>2<br>3 <br> 4</td>');
    expect(renderMarkdown('<b>x</b> <br onclick=x>')).toBe('<p>&lt;b&gt;x&lt;/b&gt; &lt;br onclick=x&gt;</p>');
  });

  test('a heading drops its closing hashes', () => {
    expect(renderMarkdown('## Title ##\n# C#', true)).toBe('<h4 id="title">Title</h4><h3 id="c">C#</h3>');
  });

  test('automatic file paths keep underscores literal inside emphasis and outside code', () => {
    expect(renderMarkdown('__src/a.ts:3__', true)).toBe(`<p><strong>${fileLinkHtml('src/a.ts:3', 'src/a.ts:3', 'src/a.ts', 3)}</strong></p>`);
    for (const path of ['src/__tests__/a.test.ts', 'src/_generated_/a.ts', '/project/__tests__/a.test.ts']) {
      const link = fileLinkHtml(path, path, path, undefined);
      expect(renderMarkdown(path, true)).toBe(`<p>${link}</p>`);
      expect(renderMarkdown(`**Read ${path}**`, true)).toBe(`<p><strong>Read ${link}</strong></p>`);
      expect(renderMarkdown(`__${path}__`, true)).toBe(`<p><strong>${link}</strong></p>`);
      expect(renderMarkdown('`' + path + '`', true)).toBe(`<p><code>${link}</code></p>`);
      expect(renderMarkdown(`[${path}](https://example.test/)`, true)).not.toContain('data-file-path');
    }
  });

  test('Windows link destinations retain separators before Markdown punctuation', () => {
    expect(renderMarkdown(String.raw`[src](src\_generated_\a.ts)`, true)).toContain('data-file-path="src/_generated_/a.ts"');
    expect(renderMarkdown(String.raw`[src](C:\Dev\_generated_\a.ts:4 "Source")`, true)).toBe('<p><a href="#file" class="file-link" data-file-path="C:/Dev/_generated_/a.ts" data-file-line="4" data-kind="code" title="Source">src</a></p>');
    expect(renderMarkdown(String.raw`[src](<C:\Dev\some folder\_generated_\a.ts:4>)`, true)).toContain('data-file-path="C:/Dev/some folder/_generated_/a.ts" data-file-line="4"');
    expect(renderMarkdown(String.raw`[src](C:\Dev\a&amp;b\_generated_\a.ts)`, true)).toContain('data-file-path="C:/Dev/a&amp;b/_generated_/a.ts"');
    expect(renderMarkdown(String.raw`[file](/tmp/a\(b\).md)`, true)).toContain('data-file-path="/tmp/a(b).md"');
    expect(renderMarkdown(String.raw`[file](a\(b\).md)`, true)).toContain('data-file-path="a(b).md"');
    expect(renderMarkdown(String.raw`[file](\\server\share\a.md)`, true)).not.toContain('data-file-path');
  });

  test('closed emphasis before a path cannot remove a trailing filename delimiter', () => {
    expect(renderMarkdown('__Done__ /tmp/__pycache__', true)).toBe(`<p><strong>Done</strong> ${fileLinkHtml('/tmp/__pycache__', '/tmp/__pycache__', '/tmp/__pycache__', undefined)}</p>`);
    expect(renderMarkdown('**Read /tmp/__pycache__**', true)).toBe(`<p><strong>Read ${fileLinkHtml('/tmp/__pycache__', '/tmp/__pycache__', '/tmp/__pycache__', undefined)}</strong></p>`);
  });

  test('an unfinished link label with a path preserves the preceding text', () => {
    expect(renderMarkdown('prefix [bad src/a.ts', true)).toBe(`<p>prefix [bad ${fileLinkHtml('src/a.ts', 'src/a.ts', 'src/a.ts', undefined)}</p>`);
    expect(renderMarkdown('prefix [bad src/a.ts][missing] (later)', true)).toBe(`<p>prefix [bad ${fileLinkHtml('src/a.ts', 'src/a.ts', 'src/a.ts', undefined)}][missing] (later)</p>`);
  });

  test('inline code keeps emphasis and links literal', () => {
    expect(renderMarkdown('`**literal**` and **bold**')).toBe('<p><code>**literal**</code> and <strong>bold</strong></p>');
    expect(renderMarkdown('`[x](https://example.test)`')).toBe('<p><code>[x](https://example.test)</code></p>');
    expect(renderMarkdown('``a ` b`` and `<tag>`')).toBe('<p><code>a ` b</code> and <code>&lt;tag&gt;</code></p>');
    expect(renderMarkdown('**`code`** and `[x](https://example.test)`')).toBe('<p><strong><code>code</code></strong> and <code>[x](https://example.test)</code></p>');
    expect(renderMarkdown('\0 `**code**`')).toBe('<p>\ufffd <code>**code**</code></p>');
  });
  test('paragraphs, headings, inline marks and links, everything escaped', () => {
    expect(renderMarkdown('one\ntwo\n\nthree')).toBe('<p>one\ntwo</p><p>three</p>');
    expect(renderMarkdown('# Title\n## Sub')).toBe('<h3>Title</h3><h4>Sub</h4>');
    expect(renderMarkdown('**bold** *it* `co` ~~gone~~ [x](https://a.b/c)')).toBe(
      '<p><strong>bold</strong> <em>it</em> <code>co</code> <del>gone</del> <a href="https://a.b/c" target="_blank" rel="noopener noreferrer">x</a></p>'
    );
    expect(renderMarkdown('<script>alert(1)</script>')).toBe('<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>');
  });

  test('a fenced block keeps its language and its text verbatim', () => {
    expect(renderMarkdown('```ts\nconst a = "<b>";\n```')).toBe(
      '<pre data-language="ts"><code>const a = &quot;&lt;b&gt;&quot;;</code></pre>'
    );
  });

  test('tildes and longer fences hold code, shorter or decorated runs inside them do not close it', () => {
    expect(renderMarkdown('~~~ts\nconst a = 1;\n\nconst b = 2;\n~~~\n\nAfter')).toBe(
      '<pre data-language="ts"><code>const a = 1;\n\nconst b = 2;</code></pre><p>After</p>'
    );
    expect(renderMarkdown('````md\n```sh\nls\n```\n````')).toBe('<pre data-language="md"><code>```sh\nls\n```</code></pre>');
    expect(renderMarkdown('```\n~~~\n```js\n```')).toBe('<pre><code>~~~\n```js</code></pre>');
    expect(renderMarkdown('~~~~\n~~~\n~~~~~')).toBe('<pre><code>~~~</code></pre>');
    expect(renderMarkdown('  ```py title="a.py"\n  x = 1\n   y = 2\n  ```')).toBe('<pre data-language="py"><code>x = 1\n y = 2</code></pre>');
    // A backtick fence's info string has no backtick: that line is inline code.
    expect(renderMarkdown('```a``` b')).toBe('<p><code>a</code> b</p>');
    // An indented fence under an open item is a code block inside that item.
    expect(renderMarkdown('- step\n  ```sh')).toBe('<ul><li>step<pre data-language="sh"><code></code></pre></li></ul>');
    expect(renderMarkdown('- item\n  ```ts\n  const x = 1;\n    nested\n  ```\n- next')).toBe(
      '<ul><li>item<pre data-language="ts"><code>const x = 1;\n  nested</code></pre></li><li>next</li></ul>'
    );
    // Text written after the block stays after it.
    expect(renderMarkdown('- Run:\n  ```sh\n  bun run build\n  ```\n  Then start\n  the app.\n- Next')).toBe(
      '<ul><li>Run:<pre data-language="sh"><code>bun run build</code></pre>Then start the app.</li><li>Next</li></ul>'
    );
  });

  test('lists nest by indentation, switch kind, and carry task boxes', () => {
    expect(renderMarkdown('- a\n  - a1\n  - a2\n- b\n1. one\n2. two')).toBe(
      '<ul><li>a<ul><li>a1</li><li>a2</li></ul></li><li>b</li></ul><ol><li>one</li><li>two</li></ol>'
    );
    expect(renderMarkdown('- [ ] todo\n- [x] done')).toBe(
      '<ul><li class="task"><input type="checkbox" disabled> todo</li><li class="task"><input type="checkbox" disabled checked> done</li></ul>'
    );
    // Indented text under an item is that item's, not a new paragraph.
    expect(renderMarkdown('- first line\n  and its rest\n- next')).toBe('<ul><li>first line and its rest</li><li>next</li></ul>');
  });

  test('ordered lists keep their first number and restart after intervening prose', () => {
    expect(renderMarkdown('4) First\n\n1) Next\n\nBetween lists.\n\n8. Later')).toBe(
      '<ol start="4"><li>First</li><li>Next</li></ol><p>Between lists.</p><ol start="8"><li>Later</li></ol>'
    );
  });

  test('a different ordered marker starts a new list', () => {
    expect(renderMarkdown('4. First\n\n8) Later')).toBe('<ol start="4"><li>First</li></ol><ol start="8"><li>Later</li></ol>');
  });

  test('a blank line still separates standalone bullet lists', () => {
    expect(renderMarkdown('- First\n\n- Later')).toBe('<ul><li>First</li></ul><ul><li>Later</li></ul>');
  });

  test('a block quote holds markdown of its own, and a rule is a rule', () => {
    expect(renderMarkdown('> quoted **bold**\n> second line\n\nafter')).toBe(
      '<blockquote><p>quoted <strong>bold</strong>\nsecond line</p></blockquote><p>after</p>'
    );
    expect(renderMarkdown('above\n\n---\n\nbelow')).toBe('<p>above</p><hr><p>below</p>');
    // Three dashes right under a paragraph are a rule too, never a list.
    expect(renderMarkdown('***')).toBe('<hr>');
  });

  test('thousands of quote marks on a line draw a few nested quotes, every word kept', () => {
    // One document per mark overflowed the stack: the answer stayed in plain text.
    const html = renderMarkdown(`Start.\n\n${'>'.repeat(20_000)} deep **word**\n\nEnd.`, true);
    expect(html).toContain('<p>deep <strong>word</strong></p></blockquote>');
    expect(html).toContain('<p>End.</p>');
    expect(html.match(/<blockquote>/g)).toHaveLength(8);
    expect(renderMarkdown('> a\n> > b\n> > > c')).toBe('<blockquote><p>a</p><blockquote><p>b</p><blockquote><p>c</p></blockquote></blockquote></blockquote>');
    expect(headingAt(`Start.\n\n${'>'.repeat(20_000)} ## Deep`, 'deep')).toBe(8);
  });

  test('a pipe table takes a header, alignments and rows, with escaped pipes kept', () => {
    const source = ['| Name | Count | Note |', '|:-----|------:|:----:|', '| a | 1 | x |', '| b \\| c | 22 |'].join('\n');
    expect(renderMarkdown(source)).toBe(
      '<table><thead><tr><th style="text-align:left">Name</th><th style="text-align:right">Count</th><th style="text-align:center">Note</th></tr></thead>' +
        '<tbody><tr><td style="text-align:left">a</td><td style="text-align:right">1</td><td style="text-align:center">x</td></tr>' +
        '<tr><td style="text-align:left">b | c</td><td style="text-align:right">22</td><td style="text-align:center"></td></tr></tbody></table>'
    );
    // Outer pipes optional; a line with a pipe and no delimiter under it is prose.
    expect(renderMarkdown('a | b\n--|--\n1 | 2')).toBe(
      '<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>'
    );
    expect(renderMarkdown('either | or')).toBe('<p>either | or</p>');
  });
});

test('a kept block is the same markup, kept apart for plain and rich rendering', () => {
  const block = 'See `packages/ui/src/app.css` and [the notes](docs/performance.md) for **why**.';
  const plain = renderMarkdown(block, false);
  const rich = renderMarkdown(block, true);
  expect(rich).not.toBe(plain);
  // Asked in both orders and again: each flag gets its own rendering back from the cache.
  expect(renderBlock(block, true)).toBe(rich);
  expect(renderBlock(block, false)).toBe(plain);
  expect(renderBlock(block, true)).toBe(rich);
  expect(renderBlock(block, false)).toBe(plain);
});

test('a cached fence keeps the right copy label and leaves live code and diagrams alone', () => {
  const block = '~~~ts\nconst x = 1;\n~~~';
  expect(renderBlock(block, true, 'Copy')).toContain('>Copy</button>');
  expect(renderBlock(block, true)).toBe(renderMarkdown(block, true));
  expect(renderBlock(block, true, 'Copier')).toContain('>Copier</button>');
  expect(renderBlock(block, true, 'A "quote" <tag>')).toContain('title="A &quot;quote&quot; &lt;tag&gt;"');
  expect(renderBlock('~~~mermaid\ngraph TD\n~~~', true, 'Copy')).not.toContain('code-copy');
});

test('links are found in linear time: a line of 32,000 brackets renders at once', () => {
  // Retrying a link regex from every `[` read to the end of the line each time: seconds per render.
  const lines = ['['.repeat(32_000), '[a'.repeat(16_000), '[a](<'.repeat(6_000), '[a](http://'.repeat(3_000)];
  const started = performance.now();
  for (const line of lines) for (const rich of [false, true]) renderMarkdown(line, rich);
  // The quadratic scan costs seconds per render; 2 s for all eight leaves room for eight loaded workers.
  expect(performance.now() - started).toBeLessThan(2000);
  expect(renderMarkdown('['.repeat(32_000))).toBe(`<p>${'['.repeat(32_000)}</p>`);
  // Unmatched brackets stay outside the link; images still become links, never remote requests.
  expect(renderMarkdown(`${'['.repeat(100)}docs](https://a.b/c)`)).toBe(`<p>${'['.repeat(99)}<a href="https://a.b/c" target="_blank" rel="noopener noreferrer">docs</a></p>`);
  expect(renderMarkdown('see ![a](<https://a.b/c d>) and [(x)](y(z)) now', true)).toBe(`<p>see <a href="https://a.b/c%20d" target="_blank" rel="noopener noreferrer">a</a> and ${fileLinkHtml('(x)', 'y(z)', 'y(z)', undefined)} now</p>`);
});

test('a thread address links to the thread, not to a file', () => {
  const thread = (address: string) => `<a href="#thread" data-thread-address="${address}">${address}</a>`;
  // `machine/thr_x` reads as a relative path, and its `/thr_x` as an absolute one.
  expect(renderMarkdown('ask boite/thr_tkw9n9qt4100rvq2jmg1 or `thr_tkw9n9qt4100rvq2jmg1`.', true))
    .toBe(`<p>ask ${thread('boite/thr_tkw9n9qt4100rvq2jmg1')} or <code>${thread('thr_tkw9n9qt4100rvq2jmg1')}</code>.</p>`);
  // Opening a thread reads no file, so a code span links it without rich links.
  expect(renderMarkdown('`boite/thr_tkw9n9qt4100rvq2jmg1`')).toBe(`<p><code>${thread('boite/thr_tkw9n9qt4100rvq2jmg1')}</code></p>`);
  expect(renderMarkdown('src/thr_tkw9n9qt4100rvq2jmg1.ts', true)).toBe(`<p>${fileLinkHtml('src/thr_tkw9n9qt4100rvq2jmg1.ts', 'src/thr_tkw9n9qt4100rvq2jmg1.ts', 'src/thr_tkw9n9qt4100rvq2jmg1.ts', undefined)}</p>`);
  // A path that goes on around the id is no thread; a link whose destination is one is.
  for (const path of ['thr_tkw9n9qt4100rvq2jmg1.ts', 'src\\thr_tkw9n9qt4100rvq2jmg1', 'thr_tkw9n9qt4100rvq2jmg1-old']) {
    expect(renderMarkdown(path, true)).not.toContain('data-thread-address');
  }
  expect(renderMarkdown('[open it](boite/thr_tkw9n9qt4100rvq2jmg1)', true))
    .toBe('<p><a href="#thread" data-thread-address="boite/thr_tkw9n9qt4100rvq2jmg1">open it</a></p>');
});

describe('diagrams and formulas', () => {
  test('a single dollar is a price or a variable, never math', () => {
    for (const text of ['between 5 $ and 10 $', 'costs $5 to $10', 'echo $PATH and $HOME', 'a $x$ b']) {
      expect(renderMarkdown(text)).not.toContain('md-math');
    }
  });

  test('formulas: inline, display on one line, display on lines of their own, and a math block', () => {
    expect(renderMarkdown('mass \\(E = mc^2\\) here')).toBe(
      '<p>mass <span class="md-math" data-tex="E = mc^2" data-source="\\(E = mc^2\\)">\\(E = mc^2\\)</span> here</p>'
    );
    expect(renderMarkdown('so $$a*b*c$$ and \\[x\\]')).toBe(
      '<p>so <span class="md-math" data-display data-tex="a*b*c" data-source="$$a*b*c$$">$$a*b*c$$</span> and <span class="md-math" data-display data-tex="x" data-source="\\[x\\]">\\[x\\]</span></p>'
    );
    expect(renderMarkdown('Text\n$$\n\\frac{a}{b} < 1\n$$\nafter')).toBe(
      '<p>Text</p><div class="md-math" data-display data-tex="\\frac{a}{b} &lt; 1" data-source="$$\n\\frac{a}{b} &lt; 1\n$$">$$\n\\frac{a}{b} &lt; 1\n$$</div><p>after</p>'
    );
    expect(renderMarkdown('\\[\n x^2 \n\\]')).toContain('<div class="md-math" data-display data-tex="x^2"');
    expect(renderMarkdown('```math\n\\sum_i i\n```')).toBe(
      '<div class="md-math" data-display data-tex="\\sum_i i" data-source="```math\n\\sum_i i\n```">```math\n\\sum_i i\n```</div>'
    );
  });

  test('math in code stays code', () => {
    expect(renderMarkdown('`$$x$$` and `\\(y\\)`')).toBe('<p><code>$$x$$</code> and <code>\\(y\\)</code></p>');
    expect(renderMarkdown('```\n$$x$$\n```')).toBe('<pre><code>$$x$$</code></pre>');
    expect(renderMarkdown('```tex\n\\[x\\]\n```')).not.toContain('md-math');
  });

  test('a formula with no closing mark stays text', () => {
    expect(renderMarkdown('$$\nx^2 +')).toBe('<p>$$\nx^2 +</p>');
    expect(renderMarkdown('open \\( and never closed')).not.toContain('md-math');
    expect(renderMarkdown('```math\nx^2')).toBe('<pre data-language="math"><code>x^2</code></pre>');
  });

  test('a closed mermaid block is marked with its source; one still being written stays code', () => {
    expect(renderMarkdown('```mermaid\nflowchart LR\n  A["<b>x</b>"] --> B\n```')).toBe(
      '<div class="md-mermaid" data-source="flowchart LR\n  A[&quot;&lt;b&gt;x&lt;/b&gt;&quot;] --&gt; B"><pre data-language="mermaid"><code>flowchart LR\n  A[&quot;&lt;b&gt;x&lt;/b&gt;&quot;] --&gt; B</code></pre></div>'
    );
    expect(renderMarkdown('```mermaid\nflowchart LR\n  A --> B')).toBe('<pre data-language="mermaid"><code>flowchart LR\n  A --&gt; B</code></pre>');
    expect(renderMarkdown('```mermaid\n```')).toBe('<pre data-language="mermaid"><code></code></pre>');
  });

  test('a closed view block is marked with its HTML; one still being written and an html block stay code', () => {
    expect(renderMarkdown('```view\n<p class="a">Hi</p>\n```')).toBe(
      '<div class="md-view" data-source="&lt;p class=&quot;a&quot;&gt;Hi&lt;/p&gt;"><pre data-language="view"><code>&lt;p class=&quot;a&quot;&gt;Hi&lt;/p&gt;</code></pre></div>'
    );
    expect(renderMarkdown('```view\n<p>Hi')).toBe('<pre data-language="view"><code>&lt;p&gt;Hi</code></pre>');
    expect(renderMarkdown('```html\n<p>Hi</p>\n```')).toBe('<pre data-language="html"><code>&lt;p&gt;Hi&lt;/p&gt;</code></pre>');
  });

  test('a closed steps, options, bars, stats or decisions block is marked in rich rendering only; one still being written stays code', () => {
    for (const kind of ['steps', 'options', 'bars', 'stats', 'decisions']) {
      expect(renderMarkdown(`\`\`\`${kind}\n* A | <b>1</b>\n\`\`\``, true)).toBe(
        `<div class="md-native md-native-${kind}" data-kind="${kind}" data-source="* A | &lt;b&gt;1&lt;/b&gt;"><pre data-language="${kind}"><code>* A | &lt;b&gt;1&lt;/b&gt;</code></pre></div>`
      );
      expect(renderMarkdown(`\`\`\`${kind}\nA | 1\n\`\`\``)).toBe(`<pre data-language="${kind}"><code>A | 1</code></pre>`);
      expect(renderMarkdown(`\`\`\`${kind}\nA | 1`, true)).toBe(`<pre data-language="${kind}"><code>A | 1</code></pre>`);
    }
    expect(renderMarkdown('```Steps\nA\n```', true)).toContain('data-kind="steps"');
    expect(renderMarkdown('~~~steps\n1. Run | ```\n~~~', true)).toContain('data-fence="~~~"');
    // Unclosed inline math delimiters finish in linear time rather than rescanning the tail.
    const started = performance.now();
    expect(renderMarkdown('$$ '.repeat(10_000))).not.toContain('md-math');
    expect(renderMarkdown(`${'\\( '.repeat(10_000)}\n\\)`)).not.toContain('md-math');
    expect(performance.now() - started).toBeLessThan(1000);
  });
});

test('a page of history is rendered in the worker before its rows draw, and here when the worker is missing or slow', async () => {
  vi.useFakeTimers();
  try {
    let delay = 10;
    const posted: string[][] = [];
    const terminated = vi.fn();
    const created = vi.fn();
    class FakeWorker {
      onmessage: ((event: MessageEvent) => void) | null = null;
      onerror: ((event: Event) => void) | null = null;
      constructor() { created(); }
      postMessage(data: { id: number; blocks: string[]; rich: boolean }): void {
        posted.push(data.blocks);
        setTimeout(() => this.onmessage?.({ data: { id: data.id, html: data.blocks.map(block => `<p>worker: ${block}</p>`) } } as MessageEvent), delay);
      }
      terminate(): void { terminated(); }
    }
    vi.stubGlobal('Worker', FakeWorker);
    vi.resetModules();
    const markdown = await import('./markdown');
    // Answered within PREPARE_WAIT_MS: the rows find the worker's HTML in the cache, nothing renders here.
    const page = markdown.prepareBlocks(['First **block**', 'Second block', 'First **block**']);
    await vi.advanceTimersByTimeAsync(10);
    expect(await page).toBe('worker');
    expect(posted).toEqual([['First **block**', 'Second block']]);
    expect(markdown.renderBlock('First **block**')).toBe('<p>worker: First **block**</p>');
    // Known blocks are not sent again.
    expect(await markdown.prepareBlocks(['Second block'])).toBe('known');
    // Slower than 50 ms: the page stops waiting and its rows render here; the late answer still fills the cache.
    delay = 200;
    const slow = markdown.prepareBlocks(['Slow block']);
    await vi.advanceTimersByTimeAsync(markdown.PREPARE_WAIT_MS);
    expect(await slow).toBe('here');
    expect(markdown.knownBlock('Slow block')).toBe(false);
    await vi.advanceTimersByTimeAsync(200);
    expect(markdown.knownBlock('Slow block')).toBe(true);
    await vi.advanceTimersByTimeAsync(WORKER_IDLE_MS);
    expect(terminated).toHaveBeenCalledOnce();
    expect(created).toHaveBeenCalledOnce();
    delay = 10;
    const afterIdle = markdown.prepareBlocks(['After idle']);
    await vi.advanceTimersByTimeAsync(10);
    expect(await afterIdle).toBe('worker');
    expect(created).toHaveBeenCalledTimes(2);
    // No worker: here, at once.
    vi.stubGlobal('Worker', undefined);
    vi.resetModules();
    const bare = await import('./markdown');
    expect(await bare.prepareBlocks(['Third block'])).toBe('here');
    expect(bare.renderBlock('Third block')).toBe('<p>Third block</p>');
  } finally {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

test('a link finds a quoted heading in the whole answer, as the renderer gives it its anchor', () => {
  const answer = 'Intro.\n\n> ## Details\n> Quoted.\n\n```\n# Not a heading\n```\n\n## Details\n';
  expect(renderMarkdown(answer, true)).toContain('id="details"');
  expect(headingAt(answer, 'details')).toBe(answer.indexOf('> ## Details'));
  expect(headingAt('>> ### Deep', 'deep')).toBe(0);
  expect(headingAt(answer, 'not-a-heading')).toBe(-1);
});
