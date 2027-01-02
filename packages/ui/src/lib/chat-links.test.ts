import { expect, test } from 'vitest';
import { chatLink, escapeHtml, fileLike, fullPath, linkTokens, richInline } from './chat-links';
import { renderMarkdown } from './markdown';

test('a copied file path is whole, resolved and in the separators of its system', () => {
  expect(fullPath('src/main.ts', 'E:\\Hexalife')).toBe('E:\\Hexalife\\src\\main.ts');
  expect(fullPath('E:/Hexalife/models/', null)).toBe('E:\\Hexalife\\models\\');
  expect(fullPath('./a/../b.ts', '/home/boite/project/')).toBe('/home/boite/project/b.ts');
  expect(fullPath('../../../x', '/a')).toBe('/x');
  expect(fullPath('/etc/hosts', 'C:/project')).toBe('/etc/hosts');
  expect(fullPath('/etc/hosts', 'C:\\project')).toBe('/etc/hosts');
  expect(fullPath('../notes.md', undefined)).toBe('../notes.md');
  expect(fullPath('notes.md', '\\\\server\\share\\project')).toBe('\\\\server\\share\\project\\notes.md');
  expect(fullPath('../..', '\\\\server\\share\\project')).toBe('\\\\server\\share\\');
  expect(fullPath('..', '/a')).toBe('/');
  expect(fullPath('..', 'C:/project')).toBe('C:\\');
});

test('rich markdown supports local paths, spaces, line numbers, file URIs and balanced URL parentheses', () => {
  expect(chatLink('C:\\project\\file.ts:12:3')).toEqual({ kind: 'file', target: 'C:/project/file.ts', line: 12 });
  expect(chatLink('file:///C:/project/report%20one.pdf')).toEqual({ kind: 'file', target: 'C:/project/report one.pdf' });
  expect(chatLink('/D:/project/session.ts:12')).toEqual({ kind: 'file', target: 'D:/project/session.ts', line: 12 });
  expect(chatLink('/D%3A/project/report%20one.pdf#L5')).toEqual({ kind: 'file', target: 'D:/project/report one.pdf', line: 5 });
  expect(chatLink('src/file.ts#L5')).toEqual({ kind: 'file', target: 'src/file.ts', line: 5 });
  const html = renderMarkdown('[PDF](<docs/report one.pdf>) [source](/project/main.ts:3) [web](https://example.test/a_(b)) https://example.test/page. `src/main.ts:8`', true);
  expect(html).toContain('data-file-path="docs/report one.pdf"');
  expect(renderMarkdown('[source](/D:/project/session.ts:12)', true)).toContain('data-file-path="D:/project/session.ts" data-file-line="12"');
  expect(html).toContain('data-file-line="3"');
  expect(html).toContain('href="https://example.test/a_(b)"');
  expect(html).toContain('href="https://example.test/page"');
  // A path in code stays code, written out whole, and links its file.
  expect(html).toContain('<code><a href="#file" class="file-link" data-file-path="src/main.ts" data-file-line="8" data-kind="code">src/main.ts:8</a></code>');
  expect(renderMarkdown('[file](src/main.ts)')).not.toContain('data-file-path');
  expect(renderMarkdown('Read src/main.ts:4 next.', true)).toContain('data-file-path="src/main.ts" data-file-line="4"');
  expect(renderMarkdown('# Project files\n\n[Jump](#project-files)', true)).toContain('id="project-files"');
});

test('a slash inside a word starts no absolute path, so the text reads as written', () => {
  for (const text of ['[image image/png, 329 bytes]', 'shows cwd/project/branch.', '(state/completion/pause/archive)', 'Task/shared only', '`--max`/`--crop`']) {
    const html = renderMarkdown(text, true);
    expect(html, text).not.toContain('data-file-path');
  }
  // A real absolute path after a space, a quote or a bracket stays a chip.
  for (const text of ['open /etc/hosts', 'open "/etc/hosts"', '(/etc/hosts)', 'run C:\\dev\\game.exe']) {
    expect(renderMarkdown(text, true), text).toContain('data-file-path');
  }
});

test('a bare local address with its port opens in the browser instead of naming a file', () => {
  expect(chatLink('192.168.1.117:7337')).toEqual({ kind: 'web', target: 'http://192.168.1.117:7337/' });
  expect(chatLink('localhost:3000/admin/#quotas')).toEqual({ kind: 'web', target: 'http://localhost:3000/admin/#quotas' });
  expect(chatLink('[::1]:8787')).toEqual({ kind: 'web', target: 'http://[::1]:8787/' });
  const html = renderMarkdown('Boite from the PC (`192.168.1.117:7337`), [dashboard](192.168.1.112:8787/admin/)', true);
  expect(html).toContain('<code><a href="http://192.168.1.117:7337/" target="_blank" rel="noopener noreferrer">192.168.1.117:7337</a></code>');
  expect(html).toContain('href="http://192.168.1.112:8787/admin/"');
  expect(html).not.toContain('data-file-path');
  // Without a port it stays plain text, so a dotted version is never a link; real files keep their line.
  expect(renderMarkdown('`1.4.2.0` and `192.168.1.117`', true)).not.toContain('<a');
  expect(chatLink('999.1.1.1:80')).toEqual({ kind: 'file', target: '999.1.1.1', line: 80 });
  expect(chatLink('src/main.ts:12')).toEqual({ kind: 'file', target: 'src/main.ts', line: 12 });
});

test('markup, executable schemes and remote file shares cannot turn into active content', () => {
  for (const value of ['javascript:alert(1)', 'data:text/html,hello', 'vbscript:foo', 'file://server/share', '//server/share']) expect(chatLink(value)).toBeNull();
  const html = renderMarkdown('[x](javascript:alert(1)) [x](data:text/html,bad) [<img onerror=x>](<docs/a"b.pdf>) ![image](https://example.test/pixel.png)', true);
  expect(html).not.toContain('href="javascript:'); expect(html).not.toContain('href="data:');
  expect(html).not.toContain('<img'); expect(html).toContain('a&quot;b.pdf');
  expect(renderMarkdown('```\n[local](file.txt)\n```', true)).not.toContain('<a');
});

test('a Steam link opens a game or its page by id and passes no launch arguments', () => {
  for (const value of ['steam://run/480', 'steam://rungameid/480', 'steam://store/480', 'steam://install/480']) expect(chatLink(value)).toEqual({ kind: 'app', target: value });
  for (const value of ['steam://run/480//-console', 'steam://run/480 -x', 'steam://open/console', 'steam://retailinstall/x', 'ms-msdt:/id']) expect(chatLink(value)).toBeNull();
});

test('path detection handles long slash sequences without repeated backtracking', () => {
  expect(fileLike(`-/${'!/'.repeat(10000)} `)).toBe(false);
  expect(fileLike('src/nested/file.ts:12')).toBe(true);
});

test('numeric ratios and dates remain text instead of automatic file links', () => {
  const source = '- 56/102 binaries processed.\n- 139 015/173 043 archive entries extracted.\n- 20 174 resources examined.';
  expect(renderMarkdown(source, true)).toBe('<ul><li>56/102 binaries processed.</li><li>139 015/173 043 archive entries extracted.</li><li>20 174 resources examined.</li></ul>');
  expect(renderMarkdown('**56/102** and ~~1/2~~', true)).toBe('<p><strong>56/102</strong> and <del>1/2</del></p>');
  for (const value of ['1/2', '2026/10/03', '1.5/2.0', '/102']) {
    expect(renderMarkdown(`${value}, then continue.`, true)).toBe(`<p>${value}, then continue.</p>`);
    expect(renderMarkdown(`(${value}), then continue.`, true)).toBe(`<p>(${value}), then continue.</p>`);
    expect(fileLike(value)).toBe(false);
    expect(renderMarkdown('`' + value + '`', true)).toBe(`<p><code>${value}</code></p>`);
  }
});

test('numeric directories and explicit links to numeric files remain clickable', () => {
  const html = renderMarkdown('2026/10/report.json /123/report.json `123/report.json` [numeric file](/123)', true);
  for (const path of ['2026/10/report.json', '/123/report.json', '123/report.json', '/123']) {
    expect(html).toContain(`data-file-path="${path}"`);
  }
});

test('a long word without spaces is scanned in linear time', () => {
  // Each took seconds: the path pattern read the whole word again from every character of it.
  for (const word of ['a/'.repeat(40_000) + 'b', 'a_b_c_'.repeat(20_000), 'a'.repeat(60_000), 'a./'.repeat(13_000) + 'b', `/a${'.'.repeat(40_000)}x`, `/a${')'.repeat(40_000)}`]) {
    const started = performance.now();
    const html = richInline(word, escapeHtml);
    expect(performance.now() - started, word.slice(0, 8)).toBeLessThan(400);
    expect(new DOMParser().parseFromString(html, 'text/html').body.textContent).toBe(word);
  }
});

test('the scan reads a path, a thread and an address where they meet', () => {
  const read = (text: string) => [...linkTokens(text)].map(token => token.text);
  expect(read('see a/b.c:12, x/y.tar.gz@v1 and a/b/')).toEqual(['a/b.c:12', 'x/y.tar.gz']);
  expect(read(':a-b/c.d ./x C:/y z:/w')).toEqual(['b/c.d', './x', 'C:/y', 'z:/w']);
  expect(read('m1/thr_abcdefghijkl thr_abcdefghijkl.ts src/thr_abcdefghijkl/x.ts')).toEqual(['m1/thr_abcdefghijkl', 'src/thr_abcdefghijkl/x.ts']);
  expect(read('<https://a.b/c> <mailto:x y> https://a.b<c')).toEqual(['<https://a.b/c>', 'https://a.b']);
});
