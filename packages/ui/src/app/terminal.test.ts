import { expect, vi } from 'vitest';
import { flushSync } from 'svelte';
import { type RpcMethodName } from '@boite/contracts';
import { store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import type { FakeClient } from '../lib/fake-client';
import { AgentsView } from '../lib/agents.svelte';
import { showTeam } from '../lib/agents-view.svelte';
import { appCommands } from '../lib/commands.svelte';
import { setExperiment } from '../lib/experiments';
import { baseName } from '../lib/terminal-marks';
import { mountOnFake, openProviderDetails, press, query, test, waitFor } from '../test/app';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

async function focusQuestion(threadId: string): Promise<HTMLButtonElement> {
  await store.client!.call('questions.ask', { threadId, text: 'Which checks?', options: ['Unit', 'Browser'] });
  const selector = '[data-testid=question-card][data-state=pending] [data-testid=question-option]';
  await waitFor(() => document.querySelector(selector) !== null);
  const option = query<HTMLButtonElement>(selector);
  option.focus();
  expect(document.activeElement).toBe(option);
  return option;
}

test.each(['mochi', 'team'])('Ctrl+J leaves the %s conversation open', async (kind) => {
  await mountOnFake('/?fake=1&agents=1');
  await waitFor(() => store.openThread !== null);
  const previous = store.openThread!.id;
  const view = AgentsView.of(store);
  await view.refresh();
  const agent = view.snapshot!.profiles[0]!;
  if (kind === 'mochi') store.showAgents(agent.id);
  else {
    setExperiment('teams', true);
    showTeam(store, await store.client!.call('teams.create', { name: 'Release crew', members: [agent.id] }));
  }
  await waitFor(() => Boolean(kind === 'mochi' ? store.openThread?.agentSessionId : store.openThread?.teamId));
  const current = store.openThread!.id;
  expect(current).not.toBe(previous);
  expect(store.page).toBe('agents');
  const option = kind === 'mochi' ? await focusQuestion(current) : null;

  press('j', { code: 'KeyJ', ctrlKey: true });
  flushSync();
  expect(store.page).toBe('agents');
  expect(store.openThread?.id).toBe(current);
  if (option) expect(document.activeElement).toBe(option);
  expect(appCommands(store, false)).not.toContainEqual(expect.objectContaining({ id: 'terminal' }));
});

test('Ctrl+J opens the shell of the thread under the chat, hides it again, and its cross ends the shell', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null);
  const threadId = store.openThread!.id;
  const option = await focusQuestion(threadId);
  const chord = () => new KeyboardEvent('keydown', { key: 'j', ctrlKey: true, bubbles: true, cancelable: true });

  expect(option.dispatchEvent(chord())).toBe(false);
  await waitFor(() => document.querySelector(`[data-testid=terminal][data-terminal-id="terminal:${threadId}"]`) !== null);
  expect(store.openThread?.id).toBe(threadId);
  expect(option.isConnected).toBe(true);
  // xterm draws what the fake shell printed: its prompt, in the thread's folder.
  await waitFor(() => document.querySelector('[data-testid=terminal-drawer]')?.textContent?.includes('PS ') === true);
  await store.open(threadId);
  await waitFor(() => document.activeElement?.classList.contains('xterm-helper-textarea') === true);

  // Back from a dropped socket, the view asks the core for the shell again.
  const reopen = vi.spyOn(store, 'openTerminal');
  store.connection = 'connecting';
  flushSync();
  store.connection = 'ready';
  flushSync();
  await waitFor(() => reopen.mock.calls.length === 1);
  expect(reopen.mock.calls[0]?.[0]).toBe(threadId);
  reopen.mockRestore();

  // T3 Code's chords, in the screen only: Ctrl+D splits, Ctrl+N opens a tab, Ctrl+W ends the shell with the keyboard.
  const inTerminal = (key: string) => document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, ctrlKey: true, bubbles: true, cancelable: true }));
  const focused = (id: string) => document.activeElement?.closest(`[data-terminal-id="${id}"]`) != null;
  expect(inTerminal('d')).toBe(false);
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-pane]').length === 2 && focused(`terminal:${threadId}:term-2`));
  expect(inTerminal('n')).toBe(false);
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-tab]').length === 2 && focused(`terminal:${threadId}:term-3`));
  // Two tabs in one folder still read apart: each is named by its first shell's number, a split's tooltip names each,
  // and the folder they all share is said by no tab.
  const names = [...document.querySelectorAll('[data-testid=terminal-tab] .name')].map((name) => name.textContent);
  expect(names).toEqual(['Terminal 1', 'Terminal 3']);
  expect(query('[data-testid=terminal-tab] [role=tab]').title.split('\n').map((line) => line.split('  ')[0])).toEqual(['Terminal 1', 'Terminal 2']);
  expect(document.querySelectorAll('[data-testid=terminal-tab-folder]')).toHaveLength(0);
  // Ctrl+N stayed the terminal's: no new thread or draft took the chat.
  expect(store.openThread?.id).toBe(threadId);
  expect(inTerminal('w')).toBe(false);
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-tab]').length === 0
    && document.querySelectorAll('[data-testid=terminal-pane]').length === 2);
  expect(store.terminalLayout(threadId)?.active).toBe(`terminal:${threadId}`);
  await waitFor(() => focused(`terminal:${threadId}`));
  expect(inTerminal('w')).toBe(false);
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-pane]').length === 1 && focused(`terminal:${threadId}:term-2`));

  expect(document.body.dispatchEvent(chord())).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=terminal-drawer]') === null);
  expect(store.terminalShown(threadId)).toBe(false);

  // The terminal is also a line of the panel selector, under its old button's id, lit while shown.
  const terminalItem = async () => {
    if (!store.panelOpen) query<HTMLButtonElement>('[data-testid=panel-toggle]').click();
    await waitFor(() => document.querySelector('[data-testid=panel-add]') !== null);
    query<HTMLButtonElement>('[data-testid=panel-add]').click();
    // Shown or hidden, it is a row of the one list, behind no door.
    await waitFor(() => document.querySelector('[data-testid=panel-add-menu] [data-value=terminal-toggle]') !== null);
    return query<HTMLButtonElement>('[data-testid=panel-add-menu] [data-value=terminal-toggle]');
  };
  const hidden = await terminalItem();
  expect(hidden.classList.contains('active')).toBe(false);
  expect(hidden.title).toContain('Ctrl+J');
  hidden.click();
  await waitFor(() => document.querySelector('[data-testid=terminal-drawer]') !== null);
  expect((await terminalItem()).classList.contains('active')).toBe(true);
  query<HTMLButtonElement>('[data-testid=panel-add]').click();
  query<HTMLButtonElement>('[data-testid=terminal-close]').click();
  await waitFor(() => document.querySelector('[data-testid=terminal-drawer]') === null);
  expect(store.terminalShown(threadId)).toBe(false);
});

test('a key limited to a terminal answers only there, and one kept outside a terminal leaves the press to the shell', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null);
  const id = `terminal:${store.openThread!.id}`;
  await store.client!.call('keybindings.set', { command: 'settings', chord: [{ key: 'mod+,', when: 'outside-terminal' }, { key: 'f7', when: 'terminal' }] });
  await waitFor(() => store.bindings.settings.keys.length === 2);
  const chord = (key: string) => new KeyboardEvent('keydown', { key, ctrlKey: true, bubbles: true, cancelable: true });
  const f7 = () => new KeyboardEvent('keydown', { key: 'F7', code: 'F7', bubbles: true, cancelable: true });

  // On the page, F7 is nobody's.
  document.body.dispatchEvent(f7());
  flushSync();
  expect(store.page).toBe('chat');
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', ctrlKey: true, bubbles: true, cancelable: true }));
  await waitFor(() => document.activeElement?.classList.contains('xterm-helper-textarea') === true);
  const screen = document.activeElement!;
  const keys = vi.spyOn(store, 'writeTerminal');
  // Ctrl+, works everywhere but here: the page leaves it to the shell and Settings stays shut.
  screen.dispatchEvent(chord(','));
  flushSync();
  await Promise.resolve();
  expect(store.page).toBe('chat');
  // F7 works here only, ahead of the shell.
  expect(screen.dispatchEvent(f7())).toBe(false);
  await waitFor(() => store.page === 'settings');
  expect(keys.mock.calls.filter(([terminal]) => terminal === id)).toEqual([]);
  keys.mockRestore();
});

test('a marked shell shows where it is and how its last command ended, and Ctrl+Shift+H brings a past command back to the prompt', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null);
  const thread = store.openThread!;
  const id = `terminal:${thread.id}`;
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', ctrlKey: true, bubbles: true, cancelable: true }));
  await waitFor(() => document.activeElement?.classList.contains('xterm-helper-textarea') === true);
  // One tab is named as the strip names each: Terminal 1, then its folder, the whole path on hover.
  expect(query('[data-testid=terminal-drawer] header .title').textContent).toBe('Terminal 1');
  expect(query('[data-testid=terminal-cwd]').textContent).toBe(baseName(thread.cwd));
  expect(query('[data-testid=terminal-cwd]').title).toBe(thread.cwd);

  // The fake shell marks each command as the core's integrated PowerShell does; `fail…` ends badly.
  store.writeTerminal(id, 'git status\r');
  store.writeTerminal(id, 'fail-build\r');
  await waitFor(() => document.querySelector('[data-testid=terminal-status]')?.classList.contains('failed') === true);

  const keys = vi.spyOn(store, 'writeTerminal');
  const screen = document.activeElement!;
  expect(screen.dispatchEvent(new KeyboardEvent('keydown', { key: 'H', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))).toBe(false);
  const items = () => [...document.querySelectorAll('[data-testid=terminal-history-item]')].map((item) => item.textContent?.trim());
  await waitFor(() => items().length === 2);
  expect(items()).toEqual(['fail-build', 'git status']);

  const input = query<HTMLInputElement>('[data-testid=terminal-history-input]');
  input.value = 'git';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => items().length === 1);
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await waitFor(() => document.querySelector('[data-testid=terminal-history]') === null);
  // The line typed so far is emptied first, then the command goes in and runs.
  expect(keys.mock.calls.map((call) => call[1])).toEqual(['\x05\x15', 'git status', '\r']);
  await waitFor(() => document.activeElement?.classList.contains('xterm-helper-textarea') === true);
  keys.mockRestore();

  // Escape from the list's close button closes the list and stays there: on the page it would stop a turn.
  query<HTMLButtonElement>('[data-testid=terminal-history-open]').click();
  await waitFor(() => document.querySelector('[data-testid=terminal-history-close]') !== null);
  const close = query<HTMLButtonElement>('[data-testid=terminal-history-close]');
  close.focus();
  const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  expect(close.dispatchEvent(escape)).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=terminal-history]') === null);

  query<HTMLButtonElement>('[data-testid=terminal-close]').click();
  await waitFor(() => document.querySelector('[data-testid=terminal-drawer]') === null);
});

test('OpenCode signs in from a terminal with its login command typed in, and closing it rechecks the account', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-tab-accounts]') !== null);
  query<HTMLButtonElement>('[data-testid=settings-tab-accounts]').click();
  await waitFor(() => document.querySelector('[data-testid=accounts-page]') !== null);
  await openProviderDetails('opencode');

  // The user's own OpenCode login gets the button too: the terminal is theirs to answer.
  // The family row holds OpenCode 2 as well: name the OpenCode member.
  const member = '[data-testid=provider-member][data-provider-id=opencode]';
  const own = `${member} [data-testid=account-row][data-account-id=a-opencode]`;
  query<HTMLButtonElement>(`${own} [data-testid=account-options]`).click();
  await waitFor(() => document.querySelector(`${own} [data-testid=account-login]`) !== null);
  const button = query<HTMLButtonElement>(`${own} [data-testid=account-login]`);
  button.click();
  await waitFor(() => document.querySelector('[data-testid=account-login-terminal] [data-testid=terminal]') !== null);
  expect(query('[data-testid=account-login-terminal] [data-testid=terminal]').getAttribute('data-terminal-id')).toBe('login:a-opencode');
  await waitFor(() => query('[data-testid=account-login-terminal]').textContent?.includes('Select provider') === true);
  expect(query('[data-testid=account-login-terminal]').textContent).toContain('opencode auth login');
  // No piped login and its code field while the terminal holds the sign-in.
  expect(document.querySelector('[data-testid=account-login-row]')).toBeNull();
  expect(query(member).getAttribute('data-step')).toBe('signing-in');

  query<HTMLButtonElement>('[data-testid=account-login-terminal-close]').click();
  await waitFor(() => document.querySelector('[data-testid=account-login-terminal]') === null);
  await waitFor(() => query(member).getAttribute('data-step') === 'ready');

  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
});

test('the guided connection signs OpenCode in from a terminal too, then hands it to the composer', async ({ app: _app }) => {
  // Signed out since: the dialog has a sign-in to offer.
  await waitFor(() => store.accountOf('a-opencode') !== null);
  store.accountOf('a-opencode')!.status = 'unauthenticated';
  store.openConnect('opencode');
  await waitFor(() => document.querySelector('[data-testid=connect-sign-in]') !== null);
  query<HTMLButtonElement>('[data-testid=connect-sign-in]').click();
  // The user's own OpenCode login, in a terminal: its menu is not something a pipe can answer.
  await waitFor(() => document.querySelector('[data-testid=connect-login-terminal] [data-testid=terminal]') !== null);
  expect(query('[data-testid=connect-login-terminal] [data-testid=terminal]').getAttribute('data-terminal-id')).toBe('login:a-opencode');
  await waitFor(() => query('[data-testid=connect-login-terminal]').textContent?.includes('opencode auth login') === true);
  expect(query('[data-testid=connect-step]').getAttribute('data-step')).toBe('signing-in');
  expect(document.querySelector('[data-testid=connect-login-input]')).toBeNull();
  // Escape inside the terminal steps back in the CLI's menu; it does not close the dialog.
  query('[data-testid=connect-login-terminal] [data-testid=terminal]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  expect(document.querySelector('[data-testid=connect-dialog]')).not.toBeNull();

  query<HTMLButtonElement>('[data-testid=connect-login-terminal-close]').click();
  await waitFor(() => document.querySelector('[data-testid=connect-use]') !== null);
  query<HTMLButtonElement>('[data-testid=connect-use]').click();
  await waitFor(() => document.querySelector('[data-testid=connect-dialog]') === null);
  expect(store.accountOf('a-opencode')?.status).toBe('ok');
});

test('a remote terminal keeps live output and answers new cursor queries while its opening response is in flight', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2 && store.openThread !== null);
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  await workspace.select(remote.store, store.openThread!.id);
  const client = remote.store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  let snapshotReady = false;
  const writes: string[] = [];
  const gate = new Promise<void>(resolve => { release = resolve; });
  const spy = vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'terminals.write') writes.push((params as { data: string }).data);
    const result = await call<RpcMethodName>(method, params);
    if (method === 'terminals.open') {
      // A query from the old screen was answered already and stays muted on replay.
      (result as { output: string }).output = '\x1b[6n' + (result as { output: string }).output;
      snapshotReady = true;
      await gate;
    }
    return result;
  });
  try {
    remote.store.toggleTerminal();
    await waitFor(() => snapshotReady);
    await call('terminals.write', { id: `terminal:${remote.store.openThread!.id}`, data: 'remote-prompt-marker' });
    // PowerShell can ask for the cursor while the opening snapshot travels back.
    // This is live output: suppressing its answer leaves the shell waiting forever.
    (client as FakeClient).emitTerminalOutput(`terminal:${remote.store.openThread!.id}`, '\x1b[6n');
    release();
    await waitFor(() => document.querySelector('[data-testid=terminal-drawer]')?.textContent?.includes('remote-prompt-marker') === true);
    await vi.waitFor(() => expect(writes.filter(data => /^\x1b\[\d+;\d+R$/.test(data))).toHaveLength(1), { timeout: 8000 });
  } finally { release(); spy.mockRestore(); }
});
