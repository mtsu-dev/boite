import { expect, spyOn } from 'bun:test';
import type { BrowserAction } from '@boite/contracts';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createBrowserFixture } from './browser/fixture.ts';
import { traceBrowserCommands } from './browser/dialog-trace.ts';
import { rejection, thrown } from './settle.ts';
import { waitFor } from './harness.ts';
import { browserCommand } from '../src/browser-cli.ts';
import type { CliIo } from '../src/cli.ts';

// What an agent's actions print and reach on a real page, split from
// browser.test.ts, which keeps the tab's own life, with a browser of its own.
const browserFixture = createBrowserFixture();
const { real, url, evaluate } = browserFixture;

// Trace click 1 opens #pop; click 2 closes #shut. Keep the native click and popup lifecycle visible on failure.
real('an element keeps its ref from one snapshot to the next, and a repeated snapshot prints only what changed', async () => {
  const { agent, threadId } = browserFixture;
  const command = async (action: BrowserAction) => (await agent.call('browser.command', { threadId, action })).value as Record<string, unknown>;
  const tree = async (view: 'diff' | 'full' = 'diff') => String((await command({ kind: 'snapshot', interactive: true, view })).text);
  const diff = (unchanged: number, ...lines: string[]) =>
    [`diff since your last snapshot of this page, ${unchanged} lines unchanged (+ added, - removed, = context); snapshot --full prints everything`, '= - heading "All rows" [ref=e4] [level=2]', ...lines].join('\n');
  await command({ kind: 'open', url: url('/rows') });
  const first = await tree();
  expect(first.split('\n').slice(0, 6)).toEqual(['- heading "Rows" [ref=e1] [level=1]', '- button "Add row" [ref=e2]', '- button "Rename" [ref=e3]', '- heading "All rows" [ref=e4] [level=2]', '- link "Item 1" [ref=e5]', '- button "Open 1" [ref=e6]']);
  expect(first.split('\n')).toHaveLength(204);
  expect(first).toContain('- button "Open 3" [ref=e10]');

  // A row inserted above every other: the refs read before it still name their elements, with no new snapshot.
  await command({ kind: 'click', selector: '@e2' });
  await command({ kind: 'click', selector: '@e10' });
  expect(await evaluate('document.title')).toBe('opened 3');
  // The next snapshot lists the new row alone, under the heading it follows, with numbers nothing had yet.
  expect(await tree()).toBe(diff(204, '+ - link "Item 101" [ref=e205]', '+ - button "Open 101" [ref=e206]'));
  await command({ kind: 'click', selector: '@e12' });
  expect(await evaluate('document.title')).toBe('opened 4');

  // A change in place is the old line and the new one, on the same ref. A
  // snapshot no agent was shown (a script's, sent without a view) is whole and
  // leaves the agent's last view as the base of the next diff.
  await command({ kind: 'click', selector: '@e3' });
  expect(String((await command({ kind: 'snapshot', interactive: true })).text).split('\n')).toHaveLength(206);
  expect(await tree()).toBe(diff(205, '- - button "Open 50" [ref=e104]', '+ - button "Renamed" [ref=e104]'));
  expect(await tree()).toBe('no change since your last snapshot of this page, 206 lines unchanged; snapshot --full prints everything');

  // --full, other options and a new document each print the whole tree.
  const whole = await tree('full');
  expect(whole.split('\n').slice(3, 8)).toEqual(['- heading "All rows" [ref=e4] [level=2]', '- link "Item 101" [ref=e205]', '- button "Open 101" [ref=e206]', '- link "Item 1" [ref=e5]', '- button "Open 1" [ref=e6]']);
  expect(whole.split('\n')).toHaveLength(206);
  expect(String((await command({ kind: 'snapshot', view: 'diff' })).text)).toStartWith('- heading "Rows" [ref=e1] [level=1]\n');
  // Each set of options keeps its own last view: the full tree in between leaves the -i one as it was.
  expect(await tree()).toBe('no change since your last snapshot of this page, 206 lines unchanged; snapshot --full prints everything');

  // A removed element's ref is refused as stale, and its number is not given again.
  await evaluate('document.querySelector("#row-3").remove()');
  expect(await thrown(command({ kind: 'click', selector: '@e10' }))).toThrow('ref @e10 is stale because the page changed: its button "Open 3" is no longer on it; take a new snapshot');
  await command({ kind: 'click', selector: '@e2' });
  expect(await tree()).toBe(diff(204, '+ - link "Item 102" [ref=e207]', '+ - button "Open 102" [ref=e208]', '- - link "Item 3" [ref=e9]', '- - button "Open 3" [ref=e10]'));

  await command({ kind: 'open', url: url('/rows?again') });
  expect(await tree()).toBe(first);

  // A whole page cut to maxChars, as an action prints it, counts what it left out and is no base for a diff.
  await command({ kind: 'open', url: url('/rows?third') });
  const cut = String((await command({ kind: 'snapshot', interactive: true, view: 'diff', maxChars: 500 })).text).split('\n');
  expect(cut.slice(0, -1).join('\n').length).toBeLessThanOrEqual(500);
  expect(cut.at(-1)).toMatch(/^\(\d+ more lines; snapshot -i prints them all\)$/);
  expect(await tree()).toBe(first);
  expect(await tree()).toBe('no change since your last snapshot of this page, 204 lines unchanged; snapshot --full prints everything');
}, 150_000);

real('select picks in a list a page builds, a click out of reach says why, and a ref follows its element when the page draws it again', async () => {
  const { agent, threadId } = browserFixture;
  const command = async (action: BrowserAction) => (await agent.call('browser.command', { threadId, action })).value as Record<string, unknown>;
  const refOf = (text: string, line: string) => /\[ref=(e\d+)\]/.exec(text.split('\n').find(entry => entry.includes(line)) ?? '')?.[1];
  await command({ kind: 'open', url: url('/lists') });
  const text = String((await command({ kind: 'snapshot', interactive: true })).text);
  expect(text).toContain('- combobox "Pick a fruit" [ref=');
  expect(text).toContain('- listbox "Sizes" [ref=');

  // A combobox is clicked open, waited for, and its option clicked natively; its name matches with any spaces.
  expect(await command({ kind: 'select', selector: '#fruit', values: ['cherry pie'] })).toMatchObject({ value: ['Cherry pie'] });
  expect(await evaluate('document.querySelector("#fruit").textContent')).toBe('Cherry\u00a0pie');
  expect(await thrown(command({ kind: 'select', selector: '#fruit', values: ['Banana'] }))).toThrow('option "Banana" is disabled; nothing was selected');
  // The list it left open is read as it is, with no second click to close it.
  expect(await thrown(command({ kind: 'select', selector: '#fruit', values: ['Mango'] }))).toThrow('no option "Mango"; options are ["Apple","Banana","Cherry pie"]');
  expect(await command({ kind: 'select', selector: '#fruit', values: ['a'] })).toMatchObject({ value: ['Apple'] });
  expect(await thrown(command({ kind: 'select', selector: '#fruit', values: ['Apple', 'Cherry pie'] }))).toThrow('this combobox takes one value; nothing was selected');
  // A combobox the page ties to no list is never matched with a list on screen, which may be another control's.
  expect(await thrown(command({ kind: 'select', selector: '#loose', values: ['Pear'] }))).toThrow('#loose ties no list to itself (no aria-controls or aria-owns)');
  // A search combobox already open with no options is reported as it stands: a click would close it.
  expect(await thrown(command({ kind: 'select', selector: '#search', values: ['Pear'] }))).toThrow('#search is open with no options');
  expect(await evaluate("document.getElementById('search').getAttribute('aria-expanded')")).toBe('true');
  expect(await evaluate('document.title')).toBe('Lists');
  // Every value is checked before the first click: an unknown one leaves the list as it was.
  expect(await thrown(command({ kind: 'select', selector: '[aria-label=Sizes]', values: ['Small', 'Huge'] }))).toThrow('no option "Huge"; options are ["Small","Large"]; nothing was selected');
  expect(await evaluate('document.querySelectorAll("[aria-label=Sizes] [aria-selected=true]").length')).toBe(0);
  // Every option is searched, past the 25 an error lists.
  expect(await command({ kind: 'select', selector: '[aria-label=Many]', values: ['Item 230'] })).toMatchObject({ value: ['Item 230'] });
  expect(await thrown(command({ kind: 'select', selector: '[aria-label=Many]', values: ['Item 231'] }))).toThrow('"Item 25"] and 205 more');
  // A listbox on the page takes several values when it says so.
  expect(await command({ kind: 'select', selector: '[aria-label=Sizes]', values: ['Small', 'Large'] })).toMatchObject({ value: ['Small', 'Large'] });
  expect(await evaluate('[...document.querySelectorAll("[aria-label=Sizes] [aria-selected=true]")].map(o => o.textContent).join()')).toBe('Small,Large');
  expect(await thrown(command({ kind: 'select', selector: '#redraw', values: ['x'] }))).toThrow('select needs a <select>, a combobox or a listbox, and this is a button');

  // A click that cannot reach its element says what keeps it out, and nothing is clicked.
  expect(await thrown(command({ kind: 'click', selector: '#hidden-parent button' }))).toThrow('element is not visible: display: none on div#hidden-parent');
  expect(await thrown(command({ kind: 'click', selector: 'button[style]' }))).toThrow('element is not visible: visibility: hidden on it');
  expect(await thrown(command({ kind: 'click', selector: 'details button' }))).toThrow('a closed <details>; click its summary to open it');
  expect(await thrown(command({ kind: 'click', selector: 'fieldset button' }))).toThrow('element is disabled: it is in fieldset Locked, a disabled fieldset; nothing was clicked');
  expect(await thrown(command({ kind: 'click', selector: 'a[href="#main"]' }))).toThrow('element is outside the viewport');
  expect(await thrown(command({ kind: 'click', selector: '#clip button' }))).toThrow('#clip button is covered by its container div#clip Clipped, which clips it out of view there');
  expect(await thrown(command({ kind: 'click', selector: 'button[aria-disabled]' }))).toThrow('element is disabled: it has aria-disabled="true"');
  expect(await evaluate('document.title')).toBe('Lists');
  // aria-disabled is the page's word, not the browser's: forced, the click reaches it.
  await command({ kind: 'click', selector: 'button[aria-disabled]', force: true });
  expect(await evaluate('document.title')).toBe('soft clicked');

  // A button drawn again is the same button: its ref follows it, and the action says so.
  const save = refOf(text, 'button "Save"'), edit = refOf(text, 'button "Edit"');
  await command({ kind: 'click', selector: '#redraw' });
  expect(await command({ kind: 'click', selector: `@${save}` })).toMatchObject({ note: `the page replaced @${save}; the command went to the button "Save" that took its place` });
  expect(await evaluate('document.title')).toBe('saved');
  // The button it named, put back, gets a ref of its own.
  await evaluate('document.body.append(window.first), true');
  const after = String((await command({ kind: 'snapshot', interactive: true })).text);
  expect(after.split('\n').filter(line => line.includes(`[ref=${save}]`))).toHaveLength(1);
  expect(after.split('\n').filter(line => line.includes('button "Save"'))).toHaveLength(2);
  // Two of them would be a guess: nothing is clicked.
  await command({ kind: 'click', selector: '#double' });
  expect(await thrown(command({ kind: 'click', selector: `@${edit}` }))).toThrow(`ref @${edit} is stale because the page changed: its button "Edit" left the page, and 2 elements now have that role and name; take a new snapshot`);

  // A page too large to search whole never proves a single twin.
  const lone = refOf(String((await command({ kind: 'snapshot', interactive: true })).text), 'button "Redraw"');
  await evaluate('document.body.prepend(...Array.from({ length: 20001 }, () => document.createElement("i"))), redraw.replaceWith(redraw.cloneNode(true)), true');
  expect(await thrown(command({ kind: 'click', selector: `@${lone}` }))).toThrow('the page is too large to tell whether one element took its place');

  // Another page numbers its refs from e1 again: one read on this page never reaches an element there,
  // even once that page has given out refs of its own (here, to name what covers a button).
  await command({ kind: 'open', url: url('/shop'), reuse: true });
  expect(await thrown(command({ kind: 'click', selector: '#hidden-under' }))).toThrow(/is covered by div#cover Cover \[ref=e\d+\]/);
  expect(await thrown(command({ kind: 'click', selector: `@${save}` }))).toThrow(`ref @${save} belongs to an earlier page, ${url('/lists')}; take a new snapshot of this one`);
}, 60_000);

real('each action prints the page it leaves: div buttons get refs, a click waits for its fetch, typing sends keys and a cover names its controls', async () => {
  const { agent, threadId, harness } = browserFixture;
  const io: CliIo = { cwd: harness.dataDir, env: {}, out: () => {}, err: () => {} };
  const cli = async (...args: string[]) => (await browserCommand(args, io, agent, threadId)).lines.join('\n');
  const opened = await cli('open', url('/widgets'));
  // A new page is printed whole; a div with a click handler and a pointer is a control with a ref.
  expect(opened).toContain('page (snapshot -i):');
  const card = /clickable "Open card" \[ref=(e\d+)\]/.exec(opened)?.[1];
  expect(card).toBeDefined();
  expect(await cli('click', `@${card}`)).toEndWith('  the page did not change');
  expect(await evaluate('document.title')).toBe('card opened');
  // The page answers this click 500 ms later by fetch: the click returns once the answer is in, with -q and no page read after it.
  expect(await cli('click', '-q', '#load')).not.toContain('page');
  expect(await evaluate('result.textContent')).toBe('loaded');
  // Typed text arrives as keys, the way a person's does, so a field that listens for them hears each one.
  await cli('type', '-q', '#word', 'hello');
  expect(await evaluate('[word.value, keys.textContent]')).toEqual(['hello', '5']);
  // A banner over the target: nothing is clicked, and the refusal names the banner's controls by ref.
  const refusal = String((await rejection(browserCommand(['click', '#buy'], io, agent, threadId))).reason);
  expect(refusal).toMatch(/#buy is covered by div#banner .*\[ref=e\d+\]; controls there: button "Accept" \[ref=e\d+\], button "Settings" \[ref=e\d+\]/);
  const accept = /button "Accept" \[ref=(e\d+)\]/.exec(refusal)![1];
  // Accepting removes the banner. On a page this short the whole list is shorter than a diff of it.
  const accepted = await cli('click', `@${accept}`);
  expect(accepted).toContain('- button "Buy"');
  expect(accepted).not.toContain('Accept');
  expect(await cli('click', '#buy')).toEndWith('  the page did not change');
  // A page that fetches its content as it loads is printed with it, and so is what a scroll loads.
  expect(await cli('open', url('/late'))).toContain('button "Loaded"');
  expect(await cli('scroll', '0', '1000')).toContain('button "More"');
  // The same for a page reached by a reload or by a link.
  expect(await cli('reload')).toContain('button "Loaded"');
  expect(await cli('click', '#again')).toContain('button "Loaded"');
  // A click that opens a window: the page printed is that window's, and it stays the current tab,
  // even when the window is still joining the conversation as the click returns.
  await cli('open', url());
  harness.core.browser.joining.delayMs = 1500;
  const popped = await cli('click', '#pop').finally(() => { harness.core.browser.joining.delayMs = 0; });
  expect(popped).toMatch(/a new window is the current tab: browser:/);
  const tabs = ((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value as { tabs: Array<{ url: string; active: boolean }> }).tabs;
  expect(tabs.find(tab => tab.active)?.url).toBe(url('/popup'));
  await cli('click', '-q', '#shut');
  // The popup closes after the click returns: the next test starts with one tab.
  for (let i = 0; i < 50 && ((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value as { tabs: unknown[] }).tabs.length > 1; i++) await Bun.sleep(100);
}, 60_000);

real('a window a page opens joins the conversation as a tab of its own', () => traceBrowserCommands(async () => {
  const { agent, threadId } = browserFixture;
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await agent.call('browser.command', { threadId, action: { kind: 'click', selector: '#pop' } });
  let tabs: Array<{ url: string; title: string }> = [];
  for (let i = 0; i < 50 && tabs.length < 2; i++) {
    await Bun.sleep(100);
    tabs = ((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value as { tabs: typeof tabs }).tabs;
  }
  expect(tabs.map(tab => tab.url)).toEqual([url(), url('/popup')]);
  // The browser holds its first request until the core has attached to it: it says what the page says.
  expect(browserFixture.agents.get('/popup')).toMatch(/ Chrome\/\d+/);
  // The popup is the active tab, and it keeps its opener: a sign-in window answers the page that opened it.
  expect(await evaluate('opener !== null && opener.document.title')).toBe('Fixture');
  const status = async () => ((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value as { tabs: typeof tabs }).tabs;
  await agent.call('browser.command', { threadId, action: { kind: 'click', selector: '#shut' } });
  for (let i = 0; i < 50 && (tabs = await status()).length > 1; i++) await Bun.sleep(100);
  expect(tabs.map(tab => tab.url)).toEqual([url()]);
  expect(await evaluate('messages.join()')).toBe('hello from ');
  // A window opened by a script, with no click behind it, is a tab too: the desktop app's webviews block none.
  expect(await evaluate(`window.open('/popup?script', 'z', 'width=400,height=300') !== null`)).toBe(true);
  for (let i = 0; i < 50 && (tabs = await status()).length < 2; i++) await Bun.sleep(100);
  expect(tabs.map(tab => tab.url)).toEqual([url(), url('/popup?script')]);
}), 150_000);

real('a window that joins slowly sends the client hints its page sends from its first request', async () => {
  const { agent, threadId, harness, clientHints } = browserFixture;
  const status = async () => ((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value as { tabs: { url: string }[] }).tabs;
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/asks-hints') } });
  for (let i = 0; i < 50 && !clientHints.has('/asks-hints/image'); i++) await Bun.sleep(100);
  // The page's own request after the site asked: what Chrome with a window sends, each brand with its full version.
  const sent = clientHints.get('/asks-hints/image');
  expect(sent).toMatch(/"Chromium";v="\d+\.\d+\.\d+\.\d+"/);
  // A window whose adoption takes 700 ms: the `--user-agent` flag alone would send an empty list.
  harness.core.browser.joining.delayMs = 700;
  try {
    expect(await evaluate("window.open('/popup?hints', 'hints') !== null")).toBe(true);
    for (let i = 0; i < 50 && (await status()).length < 2; i++) await Bun.sleep(100);
  } finally { harness.core.browser.joining.delayMs = 0; }
  expect((await status()).map(tab => tab.url)).toEqual([url('/asks-hints'), url('/popup?hints')]);
  expect(clientHints.get('/popup?hints')).toBe(sent);
}, 60_000);

real('a command that names no tab waits for every window still joining, and a window of an archived conversation is closed', async () => {
  const { agent, threadId, harness } = browserFixture;
  const browser = harness.core.browser;
  const run = (action: BrowserAction) => agent.call('browser.command', { threadId, action });
  const tabs = () => browser.status({ threadId }).tabs.map(tab => [tab.url, tab.active]);
  await run({ kind: 'open', url: url() });
  browser.joining.delayMs = 700;
  // `open` drives the window a click just opened, not the page behind it.
  await run({ kind: 'click', selector: '#pop' });
  await run({ kind: 'open', url: url('/popup?next'), reuse: true });
  expect(tabs()).toEqual([[url(), false], [url('/popup?next'), true]]);
  // A window opened while a command waits is waited for too.
  await evaluate(`window.open('/popup?one', 'one'); setTimeout(() => window.open('/popup?two', 'two'), 300); true`);
  expect((await run({ kind: 'evaluate', expression: 'location.search' })).value).toBe('?two');
  // Archived while a window joins: the waiting command is refused and the window closes with the rest.
  browser.joining.delayMs = 0;
  const resume = Promise.withResolvers<void>();
  const join = browser.joining.window.bind(browser.joining);
  const held = spyOn(browser.joining, 'window').mockImplementation((id, attach) => join(id, () => resume.promise.then(attach)));
  const waits = spyOn(browser.joining, 'windows');
  try {
    await evaluate(`window.open('/popup?late', 'late'); true`);
    // The opener can return before Chromium announces the new window.
    await waitFor(() => browser.joining.count(threadId) === 1);
    waits.mockClear();
    const waiting = thrown(run({ kind: 'evaluate', expression: 'location.search' }));
    await waitFor(() => waits.mock.calls.length > 0);
    harness.core.journal.putThread({ ...harness.core.threads.require(threadId), archived: true });
    browser.release(threadId);
    resume.resolve();
    expect(await waiting).toThrow('the agent browser needs an active conversation');
  } finally {
    resume.resolve();
    waits.mockRestore();
    held.mockRestore();
  }
  for (let i = 0; i < 50 && tabs().length > 0; i++) await Bun.sleep(100);
  expect(tabs()).toEqual([]);
}, 60_000);

real('a window a frame of another site opens is the current tab, and one its sandbox refuses holds no command', async () => {
  const { agent, threadId, harness } = browserFixture;
  const io: CliIo = { cwd: harness.dataDir, env: {}, out: () => {}, err: () => {} };
  const cli = async (...args: string[]) => (await browserCommand(args, io, agent, threadId)).lines.join('\n');
  const tabs = () => harness.core.browser.status({ threadId }).tabs;
  await cli('open', url());
  // A sandbox without allow-popups refuses the window: there is nothing to wait for.
  await evaluate(`new Promise(done => { const frame = document.createElement('iframe'); frame.id = 'boxed'; frame.sandbox = 'allow-scripts allow-same-origin'; frame.src = '/shop'; frame.onload = () => done(true); document.body.append(frame); })`);
  expect(await evaluate(`boxed.contentWindow.eval("window.open('/popup?boxed', '_blank') !== null")`)).toBe(false);
  const asked = performance.now();
  expect(await evaluate('location.pathname')).toBe('/');
  expect(performance.now() - asked).toBeLessThan(2_000);
  expect(tabs()).toHaveLength(1);
  const framed = url('/frame-popup').replace('127.0.0.1', 'localhost');
  await evaluate(`new Promise(done => { const frame = document.createElement('iframe'); frame.src = ${JSON.stringify(framed)}; frame.onload = () => done(true); document.body.append(frame); })`);
  const ref = /button "Open popup" \[ref=(e\d+)\]/.exec(await cli('snapshot', '-i'))?.[1];
  expect(ref).toBeDefined();
  // The click returns before Chrome may have told the core of the window: the page printed is still that window's.
  expect(await cli('click', `@${ref}`)).toMatch(/a new window is the current tab: browser:/);
  expect(tabs().find(tab => tab.active)?.url).toBe(`${framed.replace('/frame-popup', '/popup')}?frame`);
  await cli('click', '-q', '#shut');
  for (let i = 0; i < 50 && tabs().length > 1; i++) await Bun.sleep(100);
  expect(tabs()).toHaveLength(1);

}, 60_000);

real('a target that moves away from the native pointer is not clicked, and the next command can reach it', async () => {
  const { agent, threadId } = browserFixture;
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await evaluate(`document.body.innerHTML = '<button id="moving">Move</button>';
    window.clicks = [];
    document.addEventListener('click', event => clicks.push(event.isTrusted));
    window.escapePointer = event => { if (event.isTrusted) moving.style.transform = 'translateX(300px)'; };
    moving.addEventListener('pointermove', escapePointer); true`);
  expect(await thrown(agent.call('browser.command', { threadId, action: { kind: 'click', selector: '#moving' } }))).toThrow('did not receive native pointer movement');
  expect(await evaluate('clicks')).toEqual([]);
  await evaluate(`moving.removeEventListener('pointermove', escapePointer); moving.style.transform = ''; true`);
  await agent.call('browser.command', { threadId, action: { kind: 'click', selector: '#moving' } });
  expect(await evaluate('clicks')).toEqual([true]);
}, 150_000);

real('native pointer movement retries a selector temporarily changed by hover', async () => {
  const {agent, threadId} = browserFixture;
  await agent.call('browser.command', {threadId, action: {kind: 'open', url: url()}});
  await evaluate(`document.body.innerHTML = '<button class="ready">Hover</button>';
    window.clicks = [];
    const button = document.querySelector('button');
    button.addEventListener('click', event => clicks.push(event.isTrusted));
    button.addEventListener('pointermove', event => {
      if (!event.isTrusted) return;
      button.className = 'hovering';
      setTimeout(() => button.className = 'ready', 100);
    }, {once: true}); true`);
  await agent.call('browser.command', {threadId, action: {kind: 'click', selector: '.ready'}});
  expect(await evaluate('clicks')).toEqual([true]);
}, 150_000);

real('a burst of windows opened at once stops at the conversation tab limit', async () => {
  const { agent, threadId } = browserFixture;
  // The desktop app's webviews let a page open many windows, and so does the core's Chromium (`chromiumArgs`).
  const host = await browserFixture.fakeHost('shell');
  try {
    await host.app.call('browser.hostAttach', {});
    for (let i = 0; i < 7; i++) await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
    await evaluate(`for (let i = 0; i < 10; i++) window.open('/popup?' + i, 'burst' + i); true`);
    const count = async () => ((await agent.call('browser.command', { threadId, action: { kind: 'status' } })).value as { tabs: unknown[] }).tabs.length;
    for (let i = 0; i < 50 && await count() < 8; i++) await Bun.sleep(100);
    // Every window of the burst is announced before the first one is attached: none may pass the check on a stale count.
    await Bun.sleep(1500);
    expect(await count()).toBe(8);
  } finally { await host.close(); }
}, 150_000);

real('a click right after the viewport changes size lands on its element, and what the page then logs is kept', async () => {
  const { agent, threadId } = browserFixture;
  const fixture = readFileSync(join(import.meta.dir, '../../../tests/e2e/fixtures/browser-parity.html'), 'utf8');
  const page = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: request => new URL(request.url).pathname === '/'
    ? new Response(fixture, { headers: { 'content-type': 'text/html;charset=utf-8' } }) : new Response('missing', { status: 404 }) });
  try {
    const command = (action: BrowserAction) => agent.call('browser.command', { threadId, action });
    await command({ kind: 'open', url: page.url.href });
    await command({ kind: 'preset', preset: 'iphone-15-pro' });
    expect(await evaluate('[innerWidth,innerHeight]')).toEqual([393, 852]);
    await command({ kind: 'preset', preset: 'iphone-15-pro', orientation: 'landscape' });
    expect(await evaluate('[innerWidth,innerHeight]')).toEqual([852, 393]);
    await command({ kind: 'reset-viewport' });
    // The button sits elsewhere at each size: aimed at the old layout, the click missed it.
    await command({ kind: 'click', selector: '#diagnostic' });
    await Bun.sleep(150);
    const { entries } = (await command({ kind: 'diagnostics' })).value as { entries: Array<{ kind: string; text: string }> };
    expect(entries.some(entry => entry.kind === 'console' && entry.text.includes('Diagnostic volontaire'))).toBe(true);
    expect(entries.some(entry => entry.kind === 'exception' && entry.text.includes('Erreur volontaire'))).toBe(true);
    expect(entries.some(entry => entry.kind === 'network' && entry.text.includes('404'))).toBe(true);
  } finally { page.stop(true); }
}, 150_000);

real('click and dblclick press the button and hold the keys they are given, in the page and in a frame of another site', async () => {
  const { agent, threadId, harness } = browserFixture;
  const io: CliIo = { cwd: harness.dataDir, env: {}, out: () => {}, err: () => {} };
  const cli = async (...args: string[]) => (await browserCommand(args, io, agent, threadId)).lines.join('\n');
  const log = async () => await evaluate('log.splice(0)') as string[];
  await cli('open', '-q', url('/hints'));
  await cli('open', '-q', url('/click-probe'));
  // A right click opens the page's context menu and clicks nothing. The menu opens on the press or on the
  // release depending on the OS, so only the press, release and auxclick keep their places.
  await cli('click', '-q', '#target', '--button', 'right');
  const right = await log();
  expect(right.filter(entry => !entry.startsWith('contextmenu:'))).toEqual(['mousedown:b2:d1:c0s0a0m0:t1:p-', 'mouseup:b2:d1:c0s0a0m0:t1:p-', 'auxclick:b2:d1:c0s0a0m0:t1:pmouse1']);
  expect(right.filter(entry => entry.startsWith('contextmenu:'))).toEqual([expect.stringMatching(/^contextmenu:b2:d\d:c0s0a0m0:t1:pmouse1$/)]);
  // A middle click with keys held: auxclick, never click. The list takes a comma or a plus, in any case.
  await cli('click', '-q', '--button', 'middle', '--modifiers', 'Control+shift', '#target');
  expect(await log()).toEqual(['mousedown:b1:d1:c1s1a0m0:t1:p-', 'mouseup:b1:d1:c1s1a0m0:t1:p-', 'auxclick:b1:d1:c1s1a0m0:t1:pmouse1']);
  await cli('click', '-q', '#target', '--modifiers', 'alt,cmd');
  expect(await log()).toEqual(['mousedown:b0:d1:c0s0a1m1:t1:p-', 'mouseup:b0:d1:c0s0a1m1:t1:p-', 'click:b0:d1:c0s0a1m1:t1:pmouse1']);
  // A double click is two whole clicks, then dblclick, with the keys held throughout.
  await cli('dblclick', '-q', '#target', '--modifiers', 'shift');
  expect(await log()).toEqual(['mousedown:b0:d1:c0s1a0m0:t1:p-', 'mouseup:b0:d1:c0s1a0m0:t1:p-', 'click:b0:d1:c0s1a0m0:t1:pmouse1',
    'mousedown:b0:d2:c0s1a0m0:t1:p-', 'mouseup:b0:d2:c0s1a0m0:t1:p-', 'click:b0:d2:c0s1a0m0:t1:pmouse1', 'dblclick:b0:d2:c0s1a0m0:t1:p-']);
  // A wrong button or key is refused before anything is pressed.
  expect(String((await rejection(browserCommand(['click', '#target', '--button', 'side'], io, agent, threadId))).reason)).toContain('--button takes left, right, middle, back, forward');
  expect(String((await rejection(browserCommand(['click', '#target', '--modifiers', 'ctrl,super'], io, agent, threadId))).reason)).toContain('unknown modifier "super"');
  expect(await log()).toEqual([]);
  // Through the DOM, past a cover, the same events from the same pointer, button and keys reach the page, which can tell they are not a person's.
  await evaluate(`document.body.insertAdjacentHTML('beforeend', '<div style="position:fixed;inset:0;z-index:5"></div>'); true`);
  await cli('click', '-q', '#target', '--button', 'right', '--modifiers', 'meta', '--force');
  expect(await log()).toEqual(['mousedown:b2:d1:c0s0a0m1:t0:p-', 'contextmenu:b2:d0:c0s0a0m1:t0:pmouse1', 'mouseup:b2:d1:c0s0a0m1:t0:p-', 'auxclick:b2:d1:c0s0a0m1:t0:pmouse1']);
  await cli('dblclick', '-q', '#target', '--force');
  expect(await log()).toEqual(['mousedown:b0:d1:c0s0a0m0:t0:p-', 'mouseup:b0:d1:c0s0a0m0:t0:p-', 'click:b0:d1:c0s0a0m0:t0:pmouse1',
    'mousedown:b0:d2:c0s0a0m0:t0:p-', 'mouseup:b0:d2:c0s0a0m0:t0:p-', 'click:b0:d2:c0s0a0m0:t0:pmouse1', 'dblclick:b0:d2:c0s0a0m0:t0:p-']);
  // The back and forward buttons move through history, which no event can: through the DOM they are refused.
  for (const button of ['back', 'forward']) {
    expect(String((await rejection(browserCommand(['click', '#target', '--button', button, '--force'], io, agent, threadId))).reason)).toContain(`a click through the DOM cannot press the ${button} button; nothing was clicked`);
  }
  expect(await log()).toEqual([]);
  // Uncovered, the native back button takes the tab back a page.
  await evaluate(`document.body.lastElementChild.remove(); true`);
  await cli('click', '-q', '#target', '--button', 'back');
  for (let i = 0; i < 50 && await evaluate('document.title') !== 'Hints'; i++) await Bun.sleep(50);
  expect(await evaluate('document.title')).toBe('Hints');
  // In a frame of another site, the native press reaches its element with the same button and keys.
  await cli('open', '-q', url());
  const framed = url('/click-probe').replace('127.0.0.1', 'localhost');
  await evaluate(`new Promise(done => { const frame = document.createElement('iframe'); frame.src = ${JSON.stringify(framed)}; frame.style = 'position:absolute;left:100px;top:500px;width:400px;height:200px'; frame.onload = () => done(true); document.body.append(frame); })`);
  const ref = /button "Target" \[ref=(e\d+)\]/.exec(await cli('snapshot', '-i'))?.[1];
  expect(ref).toBeDefined();
  await cli('click', '-q', `@${ref}`, '--button', 'right', '--modifiers', 'shift');
  let messages: string[] = [];
  for (let i = 0; i < 50 && !messages.some(entry => entry.startsWith('auxclick:')); i++) { await Bun.sleep(50); messages = await evaluate('messages') as string[]; }
  expect(messages.filter(entry => !entry.startsWith('contextmenu:'))).toEqual(['mousedown:b2:d1:c0s1a0m0:t1:p-', 'mouseup:b2:d1:c0s1a0m0:t1:p-', 'auxclick:b2:d1:c0s1a0m0:t1:pmouse1']);
  expect(messages.filter(entry => entry.startsWith('contextmenu:'))).toEqual([expect.stringMatching(/^contextmenu:b2:d\d:c0s1a0m0:t1:pmouse1$/)]);
}, 60_000);

real('a snapshot hints at what tells apart controls with no name or a shared one, and a repeated snapshot stays a quiet diff', async () => {
  const { agent, threadId, harness } = browserFixture;
  const io: CliIo = { cwd: harness.dataDir, env: {}, out: () => {}, err: () => {} };
  const cli = async (...args: string[]) => (await browserCommand(args, io, agent, threadId)).lines.join('\n');
  await cli('open', '-q', url('/hints'));
  const lines = [
    '- link [ref=e1] hint="img:cart"',
    '- button [ref=e2] hint="icon:icon-trash; in:Blue mug"',
    '- button [ref=e3] hint="icon:fa-heart; in:Blue mug"',
    '- button [ref=e4] hint="img:pencil; id:edit-btn; in:Blue mug"',
    '- textbox "Email" [ref=e5] hint="name:login-email"',
    '- textbox "Email" [ref=e6] hint="name:newsletter-email"',
    '- button "Save" [ref=e7]',
    '- clickable "Edit" [ref=e8] hint="in:Invoice 1"',
    '- clickable "Edit" [ref=e9] hint="in:Invoice 2"',
    '- clickable "Archive" [ref=e10]',
  ];
  const tree = async (interactive = true) => String(((await agent.call('browser.command', { threadId, action: { kind: 'snapshot', view: 'diff', ...(interactive ? { interactive } : {}) } })).value as { text: string }).text);
  expect((await tree()).split('\n')).toEqual(lines);
  // The full tree hints the same lines, indented where they stand.
  const full = await tree(false);
  expect(full).toContain('    - button [ref=e3] hint="icon:fa-heart; in:Blue mug"');
  expect(full).toContain('- textbox "Email" [ref=e6] hint="name:newsletter-email"');
  expect(full).toContain('- button "Save" [ref=e7]\n');
  // Nothing changed, nothing printed; a third row adds its own line and leaves the hinted ones as they were.
  expect(await tree()).toBe('no change since your last snapshot of this page, 10 lines unchanged; snapshot --full prints everything');
  await evaluate(`invoices.insertAdjacentHTML('beforeend', '<li>Invoice 3 <div onclick="void 0">Edit</div></li>'); true`);
  expect(await tree()).toBe('diff since your last snapshot of this page, 10 lines unchanged (+ added, - removed, = context); snapshot --full prints everything\n+ - clickable "Edit" [ref=e11] hint="in:Invoice 3"');
  // A name no longer shared drops its hint, on both controls that shared it. On a page this short the whole list is shorter than its diff.
  await evaluate(`document.querySelector('[name=login-email]').placeholder = 'Sign-in email'; true`);
  expect((await tree()).split('\n')).toEqual([...lines.slice(0, 4), '- textbox "Sign-in email" [ref=e5]', '- textbox "Email" [ref=e6]', ...lines.slice(6, 9), '- clickable "Edit" [ref=e11] hint="in:Invoice 3"', ...lines.slice(9)]);
}, 60_000);

real('hints count names in each document apart and leave the frames of another site their share of a big snapshot', async () => {
  const { agent, threadId } = browserFixture;
  const tree = async () => String(((await agent.call('browser.command', { threadId, action: { kind: 'snapshot', interactive: true, view: 'diff' } })).value as { text: string }).text);
  // A frame of the same origin is its own document: its Save is not the page's, its two Deletes share a name.
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/hint-frames'), reuse: true } });
  expect((await tree()).split('\n')).toEqual([
    '- button "Save" [ref=e1]',
    '- iframe "Drafts" [ref=e2]',
    '- button "Save" [ref=e3]',
    '- button "Delete" [ref=e4] hint="in:Draft"',
    '- button "Delete" [ref=e5] hint="in:Final"',
  ]);
  // 550 icon buttons would fill the snapshot with their hints alone: the frame of another site is read first,
  // and the hints take the room left, from the top.
  await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/crowded'), reuse: true } });
  const text = await tree(), lines = text.split('\n');
  expect(text.length).toBeLessThanOrEqual(40_000);
  expect(text).not.toContain('- note:');
  expect(lines[0]).toBe('- button [ref=e1] hint="icon:fa-solid fa-trash-can; in:Row 1 of the long list of things to sort"');
  expect(lines.at(-12)).toMatch(/^- button \[ref=e550\]$/);
  expect(lines.slice(-10)).toEqual(Array.from({ length: 10 }, (_, i) => expect.stringMatching(new RegExp(`^- button "Frame ${i + 1}" \\[ref=e\\d+\\]$`))));
  const hinted = lines.filter(line => line.includes(' hint=')).length;
  expect(hinted).toBeGreaterThan(300);
  expect(hinted).toBeLessThan(550);
  // The same page gives the same hints: a repeated snapshot is still a quiet one.
  expect(await tree()).toStartWith('no change since your last snapshot of this page');
}, 60_000);
