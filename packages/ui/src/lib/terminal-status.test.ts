import { describe, expect, it, test } from 'vitest';
import { ShellStatusReader } from './terminal-status';
import { OscScanner, baseName, clearLineKeys, filterCommands, parseConEmuCwd, parseCwdProperty, parseFileUrl, parsePromptMark } from './terminal-marks';

function reader() {
  const seen = { running: false, exits: [] as (number | null)[], cwd: null as string | null };
  const status = new ShellStatusReader({
    running: (running) => { seen.running = running; },
    exit: (code) => { seen.exits.push(code); },
    cwd: (path) => { seen.cwd = path; }
  });
  return { status, seen };
}

const RUNNING = '\x1b]133;A\x07$ \x1b]133;B\x07\x1b]133;C\x07';

describe('ShellStatusReader', () => {
  it('ends a sequence the snapshot leaves open with output that came before the snapshot did', () => {
    const exit = reader();
    exit.status.read('1\x07', 11);
    exit.status.seed(`${RUNNING}\x1b]133;D;`, 10);
    expect(exit.seen).toMatchObject({ running: false, exits: [1] });

    const cwd = reader();
    cwd.status.read('dir\x07', 11);
    cwd.status.seed('\x1b]633;P;Cwd=/new/', 10);
    expect(cwd.seen.cwd).toBe('/new/dir');
  });

  it('starts a new parser after the socket dropped, so lost output joins nothing', () => {
    const { status, seen } = reader();
    status.seed('\x1b]633;P;Cwd=/old/', 1);
    status.unseed();
    status.read('dir\x07', 4);
    status.seed('\x1b]633;P;Cwd=/new/', 3);
    expect(seen.cwd).toBe('/new/dir');
  });

  it('keeps a command\'s end that empty prompts follow before the snapshot lands', () => {
    const { status, seen } = reader();
    status.read('\x1b]133;D;1\x07', 11);
    for (let sequence = 12; sequence <= 1011; sequence++) status.read('\x1b]133;A\x07$ ', sequence);
    status.seed(`${RUNNING}\x1b]133;D;0\x07${RUNNING}`, 10);
    expect(seen).toMatchObject({ running: false, exits: [0, 1] });
  });

  it('keeps what output too old for its buffer said when it is newer than the snapshot', () => {
    const { status, seen } = reader();
    const flood = 'x'.repeat(64 * 1024);
    status.read('\x1b]133;D;1\x07\x1b]7;file:///work\x07', 11);
    for (let sequence = 12; sequence < 20; sequence++) status.read(flood, sequence);
    status.read('\x1b]133;A\x07$ ', 20);
    status.seed(RUNNING, 10);
    expect(seen).toMatchObject({ running: false, exits: [1], cwd: '/work' });
  });

  it('lets the snapshot decide when the output that left the buffer is in it', () => {
    const { status, seen } = reader();
    status.read(`${RUNNING}\x1b]133;D;7\x07`, 1);
    for (let sequence = 2; sequence < 10; sequence++) status.read('x'.repeat(64 * 1024), sequence);
    status.seed(`${RUNNING}\x1b]133;D;7\x07${RUNNING}`, 12);
    status.read('\x1b]133;D;', 13);
    status.read('2\x07', 14);
    expect(seen).toMatchObject({ running: false, exits: [7, 2] });
  });

  it('ends a sequence the snapshot leaves open with output that then left the buffer', () => {
    const flood = (status: ShellStatusReader) => {
      for (let sequence = 12; sequence < 20; sequence++) status.read('x'.repeat(64 * 1024), sequence);
      status.read('\x1b]133;A\x07$ \x1b]133;B\x07\x1b]133;C\x07', 20);
    };
    const exit = reader();
    exit.status.read('1\x07', 11);
    flood(exit.status);
    exit.status.seed(`${RUNNING}\x1b]133;D;`, 10);
    expect(exit.seen).toMatchObject({ running: true, exits: [1] });

    const cwd = reader();
    cwd.status.read('dir\x07', 11);
    flood(cwd.status);
    cwd.status.seed('\x1b]633;P;Cwd=/new/', 10);
    expect(cwd.seen.cwd).toBe('/new/dir');

    // A sequence drops C0 controls without counting them against MAX_OSC.
    const controls = reader();
    controls.status.read(`${'\r'.repeat(4097)}1\x07`, 11);
    flood(controls.status);
    controls.status.seed(`${RUNNING}\x1b]133;D;`, 10);
    expect(controls.seen).toMatchObject({ running: true, exits: [1] });

    const lines = reader();
    lines.status.read(`${'\n'.repeat(4097)}dir\x07`, 11);
    flood(lines.status);
    lines.status.seed('\x1b]633;P;Cwd=/new/', 10);
    expect(lines.seen.cwd).toBe('/new/dir');

    // After a bare ESC, a control opens nothing, so the `]` after it is text; a `]` right after it opens a sequence.
    const text = reader();
    text.status.read('\r]133;D;1\x07', 11);
    flood(text.status);
    text.status.seed(`${RUNNING}\x1b`, 10);
    expect(text.seen).toMatchObject({ running: true, exits: [] });

    const opened = reader();
    opened.status.read(']133;D;1\x07', 11);
    flood(opened.status);
    opened.status.seed(`${RUNNING}\x1b`, 10);
    expect(opened.seen).toMatchObject({ running: true, exits: [1] });
  });

  it('ends a sequence that output leaving the buffer left open with the output still in it', () => {
    const exit = reader();
    exit.status.read(`${'x'.repeat(256 * 1024)}\x1b]133;D;`, 11);
    exit.status.read('1\x07', 12);
    exit.status.seed(RUNNING, 10);
    expect(exit.seen).toMatchObject({ running: false, exits: [1] });

    const cwd = reader();
    cwd.status.read(`${'x'.repeat(256 * 1024)}\x1b]633;P;Cwd=/new/`, 11);
    cwd.status.read('dir\x07', 12);
    cwd.status.seed(RUNNING, 10);
    expect(cwd.seen.cwd).toBe('/new/dir');
  });
});

describe('terminal marks', () => {
  test('OSC 133 reads as prompt, input, run and done with its status', () => {
    expect(parsePromptMark('A')).toEqual({ kind: 'prompt' });
    expect(parsePromptMark('B')).toEqual({ kind: 'input' });
    expect(parsePromptMark('C')).toEqual({ kind: 'run' });
    expect(parsePromptMark('D;127')).toEqual({ kind: 'done', exit: 127 });
    expect(parsePromptMark('D')).toEqual({ kind: 'done', exit: null });
    expect(parsePromptMark('P;k=i')).toBeNull();
  });

  test('a directory comes from OSC 633 Cwd or an OSC 7 file URL, Windows drives included', () => {
    expect(parseCwdProperty('P;Cwd=C:\\Users\\me')).toBe('C:\\Users\\me');
    expect(parseCwdProperty('P;HistoryFile=/x')).toBeNull();
    expect(parseFileUrl('file://host/home/me/my%20dir')).toBe('/home/me/my dir');
    expect(parseFileUrl('file:///C:/Users/me')).toBe('C:/Users/me');
    expect(parseFileUrl('not a url')).toBeNull();
    expect(parseFileUrl('file://host/tmp/100%')).toBe('/tmp/100%');
    expect(parseConEmuCwd('9;"C:\\work"')).toBe('C:\\work');
    expect(parseConEmuCwd('4;1;50')).toBeNull();
    expect(baseName('/home/me/project/')).toBe('project');
    expect(baseName('C:\\Users\\me')).toBe('me');
    expect(baseName('C:\\')).toBe('C:\\');
    expect(baseName('/')).toBe('/');
  });

  test('a released screen reads its OSC sequences from raw chunks, split ones and ST-ended ones included', () => {
    const seen: [number, string][] = [];
    const scanner = new OscScanner((code, data) => seen.push([code, data]));
    // A sequence cut inside its body, one cut between ESC and `]`, one ended by ST cut between ESC and `\`.
    for (const chunk of ['out\x1b]133;C\x07build\x1b]13', '3;D;2\x07\x1b', ']633;P;Cwd=/srv\x1b', '\\\x1b[0m\x1b]7;file:///tmp\x07']) scanner.feed(chunk);
    expect(seen).toEqual([[133, 'C'], [133, 'D;2'], [633, 'P;Cwd=/srv'], [7, 'file:///tmp']]);
    // As xterm.js 6: any escape inside a sequence ends it with what it holds, CAN cancels
    // it, other C0 controls in it are dropped, C1 ST ends it, and a giant one is skipped whole.
    seen.length = 0;
    scanner.feed('\x1b]133;A\x1b[2J\x1b]7;file:///x\x18\x1b]133;D;\r\n3\x9c\x1b]8;;' + 'x'.repeat(5000) + '\x07\x1b]133;B\x07');
    expect(seen).toEqual([[133, 'A'], [133, 'D;3'], [133, 'B']]);
  });

  test('a Windows path in a directory report arrives whole wherever the output is cut', () => {
    const reports = ['\x1b]633;P;Cwd=C:\\Users\\me\x07', '\x1b]9;9;"C:\\Users\\me"\x1b\\'];
    for (const report of reports) {
      for (let cut = 0; cut <= report.length; cut++) {
        const seen: [number, string][] = [];
        const scanner = new OscScanner((code, data) => seen.push([code, data]));
        scanner.feed(report.slice(0, cut));
        scanner.feed(report.slice(cut));
        const [code, data] = seen[0] ?? [];
        expect(seen.length, `${JSON.stringify(report)} cut at ${cut}`).toBe(1);
        expect(code === 633 ? parseCwdProperty(data!) : parseConEmuCwd(data!)).toBe('C:\\Users\\me');
      }
    }
  });

  test('the keys that empty a line suit PSReadLine on Windows, readline elsewhere, and cmd', () => {
    expect(clearLineKeys({ name: 'pwsh', kind: 'powershell', integrated: true }, true)).toBe('\x1b[F\x1b[1;5H');
    expect(clearLineKeys({ name: 'pwsh', kind: 'powershell', integrated: true }, false)).toBe('\x05\x15');
    expect(clearLineKeys({ name: 'bash', kind: 'posix', integrated: true }, false)).toBe('\x05\x15');
    expect(clearLineKeys({ name: 'cmd', kind: 'cmd', integrated: false }, true)).toBe('\x1b');
  });

  test('a history search keeps every word in any order, those starting with the query first', () => {
    const commands = ['npm run build', 'git push origin main', 'git status', 'echo git'];
    expect(filterCommands(commands, 'git')).toEqual(['git push origin main', 'git status', 'echo git']);
    expect(filterCommands(commands, 'main PUSH')).toEqual(['git push origin main']);
    expect(filterCommands(commands, '  ')).toEqual(commands);
  });
});
