import { expect, test, vi } from 'vitest';
import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';
import { FakeClient } from './fake-client';
import { Store } from './store.svelte';
import { TerminalSession, type TerminalAttachment } from './terminal-session.svelte';

test('the first buffered terminal input follows the pending resize', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  const host = document.createElement('div');
  Object.defineProperties(host, { clientWidth: { value: 800 }, clientHeight: { value: 400 } });
  document.body.append(host);
  const OriginalObserver = globalThis.ResizeObserver;
  let resized!: ResizeObserverCallback;
  globalThis.ResizeObserver = class extends OriginalObserver {
    constructor(callback: ResizeObserverCallback) {
      super(callback);
      resized = callback;
    }
  };
  const opened = vi.spyOn(Terminal.prototype, 'open');
  const terminal = () => opened.mock.contexts[0] as Terminal | undefined;
  let cols = 80;
  const fit = vi.spyOn(FitAddon.prototype, 'fit').mockImplementation(() => terminal()?.resize(cols, 24));
  const order: string[] = [];
  const resize = vi.spyOn(store, 'resizeTerminal').mockImplementation((_id, width) => { order.push(`resize ${width}`); });
  const write = vi.spyOn(store, 'writeTerminal').mockImplementation((_id, data) => { order.push(`write ${data}`); });
  let resolve!: (state: TerminalAttachment) => void;
  const start = vi.fn(() => new Promise<TerminalAttachment>(done => { resolve = done; }));
  const session = new TerminalSession(store, 'term', start, () => {});
  try {
    await store.connect();
    session.mount(host, { autofocus: false });
    await vi.waitFor(() => expect(start).toHaveBeenCalledOnce());
    terminal()!.input('x', true);
    cols = 100;
    resized([], {} as ResizeObserver);
    resolve({ id: 'term', cwd: '/workspace', output: '' });
    await vi.waitFor(() => expect(order).toContain('write x'));
    expect(order.slice(0, 2)).toEqual(['resize 100', 'write x']);
  } finally {
    session.dispose();
    resize.mockRestore();
    write.mockRestore();
    fit.mockRestore();
    opened.mockRestore();
    globalThis.ResizeObserver = OriginalObserver;
    host.remove();
    store.detach();
    client.close();
  }
});

test('a third detached terminal frees only the oldest screen, and the session can attach again', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  const host = document.createElement('div');
  Object.defineProperties(host, { clientWidth: { value: 800 }, clientHeight: { value: 400 } });
  document.body.append(host);
  const opened = vi.spyOn(Terminal.prototype, 'open');
  const disposed = vi.spyOn(Terminal.prototype, 'dispose');
  const sessions = ['a', 'b', 'c'].map(id => {
    const attachment = vi.fn(async () => ({ id, cwd: '/workspace', output: 'shell output' }));
    return { session: new TerminalSession(store, id, attachment, () => {}), attachment };
  });
  try {
    await store.connect();
    for (const { session, attachment } of sessions) {
      session.mount(host, { autofocus: false });
      await vi.waitFor(() => expect(attachment).toHaveBeenCalledOnce());
      session.unmount(host);
    }
    expect(disposed.mock.contexts).toEqual([opened.mock.contexts[0]]);
    sessions[0]!.session.mount(host, { autofocus: false });
    await vi.waitFor(() => expect(sessions[0]!.attachment).toHaveBeenCalledTimes(2));
    expect(opened).toHaveBeenCalledTimes(4);
    expect(disposed.mock.contexts).toEqual([opened.mock.contexts[0]]);
  } finally {
    for (const { session } of sessions) session.dispose();
    opened.mockRestore();
    disposed.mockRestore();
    host.remove();
    store.detach();
    client.close();
  }
});

/** A session mounted in an 800x400 host, its shell answering with `output` once `resolve` is called. */
function mountedSession(autofocus: boolean) {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  const host = document.createElement('div');
  Object.defineProperties(host, { clientWidth: { value: 800 }, clientHeight: { value: 400 } });
  document.body.append(host);
  const opened = vi.spyOn(Terminal.prototype, 'open');
  const written: string[] = [];
  const write = vi.spyOn(store, 'writeTerminal').mockImplementation((_id, data) => { written.push(data); });
  let resolve!: (state: TerminalAttachment) => void;
  const start = vi.fn(() => new Promise<TerminalAttachment>(done => { resolve = done; }));
  const session = new TerminalSession(store, 'term', start, () => {});
  return {
    store, session, written, start,
    terminal: () => opened.mock.contexts[0] as Terminal | undefined,
    mount: async () => { await store.connect(); session.mount(host, { autofocus }); },
    resolve: (state: TerminalAttachment) => resolve(state),
    cleanup: () => {
      session.dispose();
      write.mockRestore();
      opened.mockRestore();
      host.remove();
      store.detach();
      client.close();
    }
  };
}

const PROMPT = '\x1b]133;A\x07$ ';
const lines = (count: number) => Array.from({ length: count }, (_, index) => `${index + 1}\r\n`).join('');
const integrated = { id: 'term', cwd: '/workspace', shell: { name: 'bash', kind: 'posix', integrated: true } } as const;

test('keys typed before the screen has loaded reach the shell once it attaches', async () => {
  const setup = mountedSession(true);
  try {
    await setup.mount();
    // The screen takes the keyboard at once, before xterm has even loaded.
    expect(document.activeElement).toBe(setup.session.element);
    for (const key of ['e', 'c', 'h', 'o', 'x', 'Backspace', ' ', 'O', 'K']) {
      setup.session.element.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    }
    // Shift+Tab goes back through completions: it reaches the shell as its own sequence, not as Tab.
    setup.session.element.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
    await vi.waitFor(() => expect(setup.start).toHaveBeenCalledOnce());
    setup.resolve({ id: 'term', cwd: '/workspace', output: '' });
    await vi.waitFor(() => expect(setup.written).toContain('echo OK\x1b[Z'));
  } finally {
    setup.cleanup();
  }
});

test('Ctrl+Up scrolls up to the prompt above the screen', async () => {
  const setup = mountedSession(false);
  try {
    await setup.mount();
    await vi.waitFor(() => expect(setup.start).toHaveBeenCalledOnce());
    setup.resolve({ ...integrated, output: `${PROMPT}seq 1 100\r\n${lines(100)}${PROMPT}` });
    const term = await vi.waitFor(() => {
      const term = setup.terminal();
      expect(term?.buffer.active.baseY).toBeGreaterThan(0);
      return term!;
    });
    // xterm scrolls through its viewport, which jsdom gives no cell height: the target line is checked.
    const scrolled = vi.spyOn(term, 'scrollToLine');
    expect(setup.session.jump(-1)).toBe(true);
    expect(scrolled).toHaveBeenCalledWith(0);
  } finally {
    setup.cleanup();
  }
});

test('Ctrl+Up goes to the oldest line kept when the prompt above has left the scrollback', async () => {
  const setup = mountedSession(false);
  try {
    await setup.mount();
    await vi.waitFor(() => expect(setup.start).toHaveBeenCalledOnce());
    setup.resolve({ ...integrated, output: `${PROMPT}seq 1 20000\r\n${lines(20_000)}${PROMPT}` });
    const term = await vi.waitFor(() => {
      const term = setup.terminal();
      expect(term?.buffer.active.getLine(term.buffer.active.length - 1)?.translateToString(true).trim()).toBe('$');
      return term!;
    });
    const scrolled = vi.spyOn(term, 'scrollToLine');
    expect(setup.session.jump(-1)).toBe(true);
    expect(scrolled).toHaveBeenCalledWith(0);
  } finally {
    setup.cleanup();
  }
});

test('the match Find is on keeps its own colour over the selection that marks it, and loses it with the find', async () => {
  const setup = mountedSession(false);
  try {
    await setup.mount();
    await vi.waitFor(() => expect(setup.start).toHaveBeenCalledOnce());
    setup.resolve({ ...integrated, output: `${PROMPT}seq 1 30\r\n${lines(30)}${PROMPT}` });
    const term = await vi.waitFor(() => {
      const term = setup.terminal();
      expect(term?.buffer.active.getLine(term.buffer.active.length - 1)?.translateToString(true).trim()).toBe('$');
      return term!;
    });
    const decorate = vi.spyOn(term, 'registerDecoration');
    const top = () => decorate.mock.results.filter((result, index) => decorate.mock.calls[index]![0].layer === 'top' && result.value && !result.value.isDisposed);
    setup.session.find('17', true);
    const range = term.getSelectionPosition()!;
    expect(range).toBeDefined();
    // Both renderers paint a selected cell in the selection's colour unless a top decoration covers it.
    expect(top()).toHaveLength(1);
    const call = decorate.mock.calls[decorate.mock.results.indexOf(top()[0]!)]![0];
    expect(call.marker.line).toBe(range.start.y);
    expect([call.x, call.width]).toEqual([range.start.x, range.end.x - range.start.x]);
    setup.session.find('12', true);
    expect(top()).toHaveLength(1);
    setup.session.closeSearch();
    expect(top()).toHaveLength(0);
  } finally {
    setup.cleanup();
  }
});

test('a failed command\'s dot is set up once, so a redraw of the screen does not touch its tooltip', async () => {
  const setup = mountedSession(false);
  try {
    await setup.mount();
    await vi.waitFor(() => expect(setup.start).toHaveBeenCalledOnce());
    setup.resolve({ ...integrated, output: `${PROMPT}false\r\n\x1b]133;C\x07\x1b]133;D;1\x07${PROMPT}` });
    const dot = await vi.waitFor(() => {
      const dot = setup.session.element.querySelector<HTMLElement>('.command-mark[data-status=failure]');
      expect(dot?.title).toBe('exit 1');
      return dot!;
    });
    const changes: string[] = [];
    const observer = new MutationObserver((records) => { for (const record of records) changes.push(record.attributeName ?? ''); });
    observer.observe(dot, { attributes: true, attributeFilter: ['title', 'class', 'data-status'] });
    // The cursor's blink redraws its row, and xterm then renders every decoration again.
    const term = setup.terminal()!;
    term.refresh(0, term.rows - 1);
    term.refresh(0, term.rows - 1);
    await vi.waitFor(() => new Promise((done) => requestAnimationFrame(done)));
    await new Promise((done) => setTimeout(done, 50));
    observer.disconnect();
    // The webview starts its tooltip delay again at each write of the title, even of the same text.
    expect(changes).toEqual([]);
    expect(dot.title).toBe('exit 1');
  } finally {
    setup.cleanup();
  }
});

test('the scrollbar ruler gets a border colour xterm can read, not its white default', async () => {
  const setup = mountedSession(false);
  try {
    await setup.mount();
    const term = await vi.waitFor(() => {
      const term = setup.terminal();
      expect(term).toBeDefined();
      return term!;
    });
    // xterm reads only an opaque colour or #rrggbb(aa) here; "transparent" falls back to white.
    expect(term.options.theme?.overviewRulerBorder).toMatch(/^#[0-9a-f]{6}$/i);
  } finally {
    setup.cleanup();
  }
});

test('a key limited to a terminal goes to the page ahead of the shell, and one kept outside a terminal stays with the shell', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  const host = document.createElement('div');
  Object.defineProperties(host, { clientWidth: { value: 800 }, clientHeight: { value: 400 } });
  document.body.append(host);
  let handler: ((event: KeyboardEvent) => boolean) | undefined;
  const attach = vi.spyOn(Terminal.prototype, 'attachCustomKeyEventHandler').mockImplementation((custom) => { handler = custom; });
  const session = new TerminalSession(store, 'term', async () => ({ id: 'term', cwd: '/workspace', output: '' }), () => {});
  const key = (init: KeyboardEventInit) => new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
  try {
    await store.connect();
    await client.call('keybindings.set', { command: 'settings', chord: [{ key: 'mod+alt+,', when: 'outside-terminal' }, { key: 'mod+y', when: 'terminal' }] });
    await vi.waitFor(() => expect(store.bindings.settings.keys).toHaveLength(2));
    session.mount(host, { autofocus: false });
    await vi.waitFor(() => expect(handler).toBeDefined());
    // False hands the key to the page: Ctrl+Y limited to a terminal goes there ahead of the shell, which keeps every other Ctrl+letter.
    expect(handler!(key({ key: 'y', ctrlKey: true }))).toBe(false);
    expect(handler!(key({ key: 'u', ctrlKey: true }))).toBe(true);
    // The key kept outside a terminal is the shell's here.
    expect(handler!(key({ key: ',', ctrlKey: true, altKey: true }))).toBe(true);
    // Ctrl+J, the way back out, still reaches the page.
    expect(handler!(key({ key: 'j', ctrlKey: true }))).toBe(false);
  } finally {
    session.dispose();
    attach.mockRestore();
    host.remove();
    store.detach();
    client.close();
  }
});
