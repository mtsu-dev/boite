import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { invoke } from '@tauri-apps/api/core';
import { ATTACHMENT_MAX_BYTES, RpcErrorCode, type CoreLogRecord, type CoreLogsQuery } from '@boite/contracts';
import { RpcFailure } from '../lib/client';
import DiagnosticsPage from './DiagnosticsPage.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';
import type { Store } from '../lib/store.svelte';

vi.mock('@tauri-apps/api/core', async importOriginal => ({
  ...await importOriginal<typeof import('@tauri-apps/api/core')>(),
  invoke: vi.fn(),
}));

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockReset();
  delete (navigator as { share?: unknown }).share;
  delete (navigator as { canShare?: unknown }).canShare;
});

/** `core.logs` as the core answers it: newest first, `since` and `until` inclusive, at most `limit`. */
function logs(records: CoreLogRecord[], query: CoreLogsQuery): CoreLogRecord[] {
  return records
    .filter(record => (query.since === undefined || record.at >= query.since) && (query.until === undefined || record.at <= query.until))
    .sort((a, b) => b.at - a.at)
    .slice(0, query.limit ?? 100);
}

async function settle(): Promise<void> {
  for (let round = 0; round < 20; round += 1) { await Promise.resolve(); await tick(); }
  flushSync();
}

test('the log reads nothing until opened; then a burst past one page between two reads reaches the page whole, and rows the cap drops leave Load older', async () => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  const start = Date.now();
  const record = (index: number): CoreLogRecord => ({ id: `r${index}`, runId: 'run_test', level: 'info', at: start - 60_000 + index, origin: 'core', source: 'test', event: 'test.line', message: `line ${index}` });
  const records = Array.from({ length: 10 }, (_, index) => record(index));
  const call = vi.fn(async (method: string, params: CoreLogsQuery) => {
    if (method === 'core.logs') return logs(records, params);
    return new Promise(() => {});
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  // The log is folded until asked for, and folded it reads nothing.
  expect(call.mock.calls.some(([method]) => method === 'core.logs')).toBe(false);
  await vi.advanceTimersByTimeAsync(3000);
  expect(call.mock.calls.some(([method]) => method === 'core.logs')).toBe(false);
  document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-log-toggle]')!.click();
  await settle();
  const shown = () => [...document.querySelectorAll('[data-testid=diagnostics-record]')].length;
  expect(shown()).toBe(10);
  expect(document.querySelector('[data-testid=diagnostics-older]')).toBeNull();

  // 450 records in one interval: more than the 200 one read returns.
  for (let index = 10; index < 460; index += 1) records.push(record(index));
  await vi.advanceTimersByTimeAsync(3000);
  await settle();
  expect(shown()).toBe(460);

  // Past the 2000 rows the page keeps, the oldest leave the view and Load older offers them again.
  for (let index = 460; index < 2100; index += 1) records.push(record(index));
  for (let round = 0; round < 3; round += 1) { await vi.advanceTimersByTimeAsync(3000); await settle(); }
  expect(shown()).toBe(2000);
  expect(document.querySelector('[data-testid=diagnostics-older]')).not.toBeNull();
});

test('a core older than the anonymized log names its machine and turns off the export and the report it cannot answer', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'core.logs') return [];
    throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: `unknown method ${method}` });
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null, core: { hostname: 'boite' } } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  const outdated = document.querySelector('[data-testid=diagnostics-outdated]');
  expect(outdated?.textContent).toContain('Boite on boite');
  expect(document.querySelector('[data-testid=diagnostics-problems]')).toBeNull();
  expect((document.querySelector('[data-testid=diagnostics-export]') as HTMLButtonElement).disabled).toBe(true);
  expect((document.querySelector('[data-testid=diagnostics-report]') as HTMLButtonElement).disabled).toBe(true);
  expect(document.body.textContent).not.toContain('unknown method');
  expect(call.mock.calls.map(([method]) => method)).not.toContain('diagnostics.export');
});

test('the desktop saves an anonymized export over 5 MiB through its file ticket', async () => {
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  const endpointUrl = 'http://127.0.0.1:4311';
  const name = 'boite-diagnostics-test.txt';
  const url = `/file/${'a'.repeat(64)}`;
  const text = 'Synthetic anonymized report.\n'.repeat(200_000);
  const bytes = new TextEncoder().encode(text).byteLength;
  expect(bytes).toBeGreaterThan(ATTACHMENT_MAX_BYTES);
  let refusal: string | null = null;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'save_attachment' && ArrayBuffer.isView(args) && args.byteLength > ATTACHMENT_MAX_BYTES) {
      refusal = `body: expected at most ${ATTACHMENT_MAX_BYTES} bytes, got ${args.byteLength}`;
      throw new Error(refusal);
    }
    return { path: `/Downloads/${name}`, opened: false } as never;
  });
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.exportFile') return { name, bytes, url };
    if (method === 'diagnostics.export') return { name, text };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, endpointUrl, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-export]')!.click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=diagnostics-export-note]')).not.toBeNull());
  expect(refusal).toBeNull();
  expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).toEqual(['save_attachment_url']);
  expect(vi.mocked(invoke).mock.calls[0]?.[1]).toEqual({ name, url: `${endpointUrl}${url}`, open: false });
  const note = document.querySelector('[data-testid=diagnostics-export-note]')!;
  // Where it went, said to a screen reader too.
  expect(note.textContent).toMatch(new RegExp(`^Saved ${name.replace(/\./g, "\\.")} \\(.+\\) in /Downloads\\.$`));
  expect(note.getAttribute('role')).toBe('status');
  // The report writes an export of its own: the line about the older one goes.
  document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-report]')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=diagnostics-export-note]')).toBeNull();
});

test.each([
  { repeats: 1, note: 'Saved boite-diagnostics-test.txt' },
  { repeats: 200_000, note: 'Update it in Settings, Machines and updates' },
])('a desktop connected to an older core shows $note', async ({ repeats, note }) => {
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  vi.stubGlobal('matchMedia', () => ({ matches: false }));
  vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL: vi.fn(() => 'blob:diagnostics'), revokeObjectURL: vi.fn() }));
  const download = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const name = 'boite-diagnostics-test.txt';
  const text = 'Synthetic report with accents é.\n'.repeat(repeats);
  const body = new TextEncoder().encode(text);
  vi.mocked(invoke).mockResolvedValue({ path: `/Downloads/${name}`, opened: false });
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.exportFile') throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: `unknown method ${method}` });
    if (method === 'diagnostics.export') return { name, text };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, endpointUrl: 'http://127.0.0.1:4311', owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-export]')!.click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=diagnostics-export-note]')).not.toBeNull());
  expect(document.querySelector('[data-testid=diagnostics-export-note]')?.textContent).toContain(note);
  expect(call.mock.calls.filter(([method]) => method.startsWith('diagnostics.export')).map(([method]) => method)).toEqual(['diagnostics.exportFile', 'diagnostics.export']);
  expect(download).not.toHaveBeenCalled();
  if (body.byteLength <= ATTACHMENT_MAX_BYTES) {
    expect(invoke).toHaveBeenCalledExactlyOnceWith('save_attachment', body, expect.objectContaining({ headers: { 'x-boite-name': name, 'x-boite-open': '0' } }));
  } else {
    expect(invoke).not.toHaveBeenCalled();
  }
});

test.each(['browser', 'phone'] as const)('the %s still receives the full text export', async platform => {
  const name = 'boite-diagnostics-test.txt';
  const text = 'Synthetic report with accents é.\n';
  const createObjectURL = vi.fn((_file: File) => 'blob:diagnostics');
  const download = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const share = vi.fn(async (_data: ShareData) => {});
  vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL, revokeObjectURL: vi.fn() }));
  vi.stubGlobal('matchMedia', () => ({ matches: platform === 'phone' }));
  Object.assign(navigator, { canShare: () => true, share });
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.export') return { name, text };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, endpointUrl: 'https://core.example', owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-export]')!.click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=diagnostics-export-note]')?.textContent).toContain(name));
  expect(call.mock.calls.filter(([method]) => method.startsWith('diagnostics.export')).map(([method]) => method)).toEqual(['diagnostics.export']);
  expect(invoke).not.toHaveBeenCalled();
  if (platform === 'phone') {
    expect(share).toHaveBeenCalledOnce();
    const file = share.mock.calls[0]?.[0].files?.[0];
    expect(file?.name).toBe(name);
    expect(await file?.text()).toBe(text);
  } else {
    expect(download).toHaveBeenCalledOnce();
    const file = createObjectURL.mock.calls[0]?.[0];
    expect(file?.name).toBe(name);
    expect(await file?.text()).toBe(text);
  }
});

test('a problem shows its last-seen time and opens to the full message and source', async () => {
  const problem = { origin: 'core', source: 'test', event: 'test.failed', level: 'error', count: 1, firstAt: Date.now() - 2_400_000, lastAt: Date.now() - 2_400_000, message: 'The agent stopped before answering because it could not open its working directory.', threadIds: [] };
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.summary') return { problems: [problem] };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  const row = document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-problem]')!;
  expect(row.querySelector('.when')?.textContent).toBe('last seen 40m ago');
  row.click();
  await settle();
  const detail = row.nextElementSibling;
  expect(detail?.textContent).toContain(problem.message);
  // The source in words, not the identifiers joined.
  expect(detail?.querySelector('[data-testid=diagnostics-problem-source]')?.textContent).toBe('Logged by Core, event test.failed');
  expect(detail?.textContent).not.toContain('core/test/');
});

test('a problem of a kind the app has no sentence for reads in its language by where it was logged, full title on hover', async () => {
  await setLocaleSetting('fr');
  const problem = { origin: 'core', source: 'core', event: 'core.log', level: 'warn', count: 1, firstAt: Date.now() - 60_000, lastAt: Date.now() - 60_000, message: 'the keeper stops: SIGTERM', threadIds: [] };
  const known = { origin: 'ui', source: 'window', event: 'ui.error', level: 'error', count: 1, firstAt: Date.now() - 60_000, lastAt: Date.now() - 60_000, message: 'The interface hit an error: ResizeObserver loop', threadIds: [] };
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.summary') return { problems: [problem, known] };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  try {
    running = mount(DiagnosticsPage, { target: document.body, props: { store } });
    await settle();
    const names = [...document.querySelectorAll<HTMLElement>('[data-testid=diagnostics-problem] .name')];
    expect(names.map(name => name.textContent)).toEqual(['L\'interface a rencontré une erreur.', 'Un problème est survenu dans Boite sur cette machine.']);
    expect(names.map(name => name.title)).toEqual(names.map(name => name.textContent));
  } finally {
    await setLocaleSetting('en');
  }
});

test('kinds of problems that read alike share a row, each with its own line in the detail', async () => {
  const at = Date.now() - 60_000;
  const one = { origin: 'core', source: 'core', event: 'core.log', level: 'warn', count: 2, firstAt: at, lastAt: at, message: 'the keeper stops: SIGTERM', threadIds: [] };
  const other = { ...one, source: 'hub', event: 'hub.slow', count: 3, lastAt: at - 60_000, message: 'a client reads too slowly' };
  const worse = { ...one, level: 'error', count: 1, message: 'the journal is full' };
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.summary') return { problems: [one, other, worse] };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  const rows = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=diagnostics-problem]')];
  // A level of its own is a row of its own, the errors first.
  expect(rows.map(row => [row.querySelector<HTMLElement>('.level')?.dataset.level, row.querySelector('.times')?.textContent])).toEqual([['error', '1×'], ['warn', '5×']]);
  rows[1]!.click();
  await settle();
  const detail = rows[1]!.nextElementSibling!.textContent!;
  for (const text of [one.message, other.message, 'event core.log', 'event hub.slow']) expect(detail).toContain(text);
  expect(detail).not.toContain(worse.message);
});

test('the uptime counts on while the machine\'s facts are open', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.summary') return { problems: [], counts: { debug: 0, info: 0, warn: 0, error: 0 }, logFiles: [], environment: { version: '2.1.0', channel: 'stable', platform: 'linux', osRelease: '6', arch: 'x64', uptimeMs: 60_000 } };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-about]')!.click();
  await settle();
  const before = document.querySelector('[data-testid=diagnostics-uptime]')!.textContent;
  await vi.advanceTimersByTimeAsync(5_000);
  flushSync();
  expect(document.querySelector('[data-testid=diagnostics-uptime]')!.textContent).not.toBe(before);
});

test('a problem of a known kind reads in the app\'s language, the machine\'s line kept in its detail', async () => {
  await setLocaleSetting('fr');
  const problem = { origin: 'core', source: 'accounts', event: 'account.status', level: 'warn', count: 1, firstAt: Date.now() - 3_600_000, lastAt: Date.now() - 3_600_000, message: 'Account acc_j3prn5sb9q6jz3bzncpz of opencode went from unknown to unauthenticated', threadIds: [] };
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.summary') return { problems: [problem] };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  try {
    running = mount(DiagnosticsPage, { target: document.body, props: { store } });
    await settle();
    const row = document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-problem]')!;
    expect(row.querySelector('.name')?.textContent).toBe('Un compte n\'est plus connecté, ou sa connexion ne fonctionne plus.');
    expect(row.textContent).not.toContain('acc_');
    row.click();
    await settle();
    expect(row.nextElementSibling?.textContent).toContain('Ligne du journal');
    expect(row.nextElementSibling?.textContent).toContain(problem.message);
  } finally {
    await setLocaleSetting('en');
  }
});

test('a sign-in problem names the provider of its account', async () => {
  await setLocaleSetting('fr');
  const problem = { origin: 'core', source: 'accounts', event: 'account.status', level: 'warn', count: 1, firstAt: Date.now() - 3_600_000, lastAt: Date.now() - 3_600_000, message: 'Account acc_1 of opencode went from unknown to unauthenticated', threadIds: [], providerId: 'opencode' };
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.summary') return { problems: [problem], counts: { debug: 26, info: 125, warn: 1, error: 0 } };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const providerOf = (id: string) => id === 'opencode' ? { id, name: 'OpenCode' } : undefined;
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null, providerOf } as unknown as Store;
  try {
    running = mount(DiagnosticsPage, { target: document.body, props: { store } });
    await settle();
    const row = document.querySelector<HTMLButtonElement>('[data-testid=diagnostics-problem]')!;
    expect(row.querySelector('.name')?.textContent).toBe('Un compte OpenCode n\'est plus connecté, ou sa connexion ne fonctionne plus.');
    expect(document.body.textContent).toContain('125 infos');
  } finally {
    await setLocaleSetting('en');
  }
});

test('a count of one takes the singular word: "1 detail", never "1 details"', async () => {
  const environment = { version: '2.4.0', channel: 'stable', platform: 'linux', osRelease: '6.8', arch: 'x64', uptimeMs: 60_000 };
  const call = vi.fn(async (method: string) => {
    if (method === 'diagnostics.summary') return { generatedAt: Date.now(), environment, problems: [], threads: [], logFiles: [], counts: { debug: 1, info: 4, warn: 1, error: 2 }, since: Date.now() - 86_400_000 };
    if (method === 'core.logs') return [];
    return new Promise(() => {});
  });
  const store = { client: { call }, owner: true, connection: 'ready', threads: [], settings: null } as unknown as Store;
  running = mount(DiagnosticsPage, { target: document.body, props: { store } });
  await settle();
  const counts = Array.from(document.querySelectorAll('[data-testid=diagnostics-counts] .count')).map(el => el.textContent?.replace(/\s+/g, ' ').trim());
  expect(counts).toEqual(['2 errors', '1 warning', '4 info', '1 detail']);
});
