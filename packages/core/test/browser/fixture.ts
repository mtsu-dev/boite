import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { RemoteBrowserFrame, RpcParams } from '@boite/contracts';
import { connect, rpcErrorOf, type CoreClient } from '../../src/client.ts';
import { chromiumArgs, findChromium, waitForEndpoint } from '../../src/browser/chromium.ts';
import { echoThread, startTestCore, type TestCore } from '../harness.ts';
import { TextSocket } from '../../src/ws-client.ts';

const PAGE = `<!doctype html><title>Fixture</title>
<style>body{margin:0;font:16px sans-serif} button{position:absolute;left:100px;top:100px;width:200px;height:80px}</style>
<button id="go" onclick="document.title='clicked'">Go</button>
<input id="name" style="position:absolute;left:100px;top:220px">
<a id="pop" href="#" style="position:absolute;left:100px;top:300px" onclick="window.open('/popup','x','width=400,height=300');return false">Popup</a>
<p id="words" style="position:absolute;left:100px;top:360px;margin:0;width:400px">Select these words</p>
<select id="day" style="position:absolute;left:100px;top:420px;width:120px;height:32px"><option>1</option><option selected>20</option><option disabled>21</option><option hidden>22</option><optgroup label="Late"><option value="30">Thirty</option></optgroup></select>
<script>console.error('boom'); fetch('/missing?token=secret'); window.messages = []; addEventListener('message', event => messages.push(event.data));</script>`;

// agent-browser's commands: refs, a form that navigates, dialogs, a covered element.
const SHOP = `<!doctype html><title>Shop</title>
<h1>Shop</h1>
<form action="/sent"><label>Name <input name="name"></label><button>Send</button></form>
<select id="size"><option>Small</option><option value="l">Large</option></select>
<label><input type="checkbox" id="gift" checked> Gift</label>
<button id="ask" onclick="this.textContent = confirm('Sure?') ? 'yes' : 'no'">Ask</button>
<button id="later" onclick="fetch('/later').then(() => { document.title = confirm('Later?') ? 'later yes' : 'later no'; return fetch('/later/done') })">Later</button>
<button id="hidden-under" style="position:absolute;left:0;top:400px;width:120px;height:40px">Under</button>
<div id="cover" style="position:absolute;left:0;top:400px;width:200px;height:60px;background:#ccc">Cover</div>
<p id="note">Free delivery</p>`;

// A page that loads its data from an API with a credential, as most sites do: `browser network` finds the call.
const APP = `<!doctype html><title>App</title>
<button id="load" onclick="fetch('/api/items?page=2&token=abc123', { method: 'POST', headers: { 'content-type': 'application/json', authorization: 'Bearer s3cret-value' }, body: JSON.stringify({ query: 'shoes', password: 'hunter2' }) }).then(r => r.json()).then(d => document.title = 'loaded ' + d.items.length)">Load</button>`;

// A list an agent works through: 100 rows of a link and a button, one button that adds a row above them, one that renames a row where it is.
const ROWS = `<!doctype html><title>Rows</title>
<h1>Rows</h1>
<button id="add" onclick="rows.insertAdjacentHTML('afterbegin', row(++made))">Add row</button>
<button id="rename" onclick="document.querySelector('#row-50 button').textContent = 'Renamed'">Rename</button>
<h2>All rows</h2>
<ul id="rows"></ul>
<script>
const row = n => '<li id="row-' + n + '"><a href="#item-' + n + '">Item ' + n + '</a> <button onclick="document.title = \\'opened ' + n + '\\'">Open ' + n + '</button></li>';
let made = 100;
for (let n = 1; n <= made; n++) rows.insertAdjacentHTML('beforeend', row(n));
</script>`;

/**
 * How long a sleeping tab's step that missed its time is still listened to
 * (`LATE_MS` in `browser/sleep.ts`): its late answer, or the timeout that says
 * none came, is heard within it.
 */
const SLEEP_LATE_MS = 30_000;
/** A call a stalled sleep step failed: its probe and its late answer arrive after the call's own failure. */
const STALLED_CALL = / failed: the browser did not answer \S+ within \d+ seconds/;

/**
 * The causes of the calls that failed unexpectedly: a client only gets "Something went wrong".
 * A stalled sleep step says what it was only after its call failed, so the
 * core stays up until each one did, for `SLEEP_LATE_MS` at most.
 */
export class CoreFailures {
  readonly lines: string[] = [];
  /** Failed calls whose stalled step has not reported yet: only a report heard after the call answers it. */
  #calls = 0;
  /** Stalled steps still owed a late answer. */
  #owed = 0;
  /** Late answers heard before their step's probe reported, which can take 1 s more than the answer. */
  #early = 0;
  #heard = () => {};
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private windowMs = SLEEP_LATE_MS, private wait = (ms: number) => new Promise<void>(resolve => { this.#timer = setTimeout(resolve, ms); })) {}

  record(message: string, event: unknown): void {
    // What a sleeping tab's stalled step turned out to be explains a wake that failed (`browser/sleep.ts`).
    // A step's call fails before its probe and its late answer report, and a freeze that stalled fails no call.
    if (event === 'rpc.failed') { if (STALLED_CALL.test(message)) this.#calls++; }
    else if (event === 'browser.sleep-stalled') {
      if (this.#calls > 0) this.#calls--;
      if (this.#early > 0) this.#early--; else this.#owed++;
    } else if (event === 'browser.sleep-late') {
      if (this.#owed > 0) this.#owed--; else this.#early++;
    } else return;
    this.lines.push(message);
    this.#heard();
  }

  /** False when the window ended before every stalled step's probe and late answer arrived. */
  async settle(): Promise<boolean> {
    const waiting = () => this.#calls > 0 || this.#owed > 0 || this.#early > 0;
    if (!waiting()) return true;
    let ended = false;
    const end = this.wait(this.windowMs).then(() => { ended = true; });
    try {
      while (waiting() && !ended) await Promise.race([end, new Promise<void>(resolve => { this.#heard = resolve; })]);
    } finally {
      clearTimeout(this.#timer);
      this.#heard = () => {};
    }
    return !waiting();
  }
}

export const DOWNLOAD_SCRIPT = '#!/bin/sh\necho downloaded\n';
export const DOWNLOAD_PROGRAM = Buffer.concat([Buffer.from('MZ'), Buffer.alloc(126)]);

/**
 * A page built from divs, as many sites are: a card that is clickable only
 * by its handler and pointer, a button whose answer arrives by fetch, a field
 * that counts the keys typed in it, and a cookie banner over a button.
 */
const WIDGETS = `<!doctype html><title>Widgets</title>
<div id=card style="cursor:pointer;width:200px;padding:8px" onclick="document.title='card opened'">Open card</div>
<button id=load onclick="fetch('/slow').then(r => r.text()).then(t => { result.textContent = t })">Load</button>
<p id=result></p>
<input id=word aria-label=Word onkeydown="keys.textContent = Number(keys.textContent) + 1"><span id=keys>0</span>
<button id=buy style="position:fixed;left:20px;bottom:50px">Buy</button>
<div id=banner style="position:fixed;left:0;right:0;bottom:0;height:200px;z-index:10;background:#eee">We use cookies <button onclick="banner.remove()">Accept</button><button>Settings</button></div>
`;

/** A page that fetches its content once loaded, and loads more when it is scrolled, each answer 500 ms late. */
const LATE = `<!doctype html><title>Late</title>
<a id=again href="/late?again">Again</a>
<div id=list style="height:3000px"></div>
<script>
const add = name => fetch('/slow').then(() => { const b = document.createElement('button'); b.textContent = name; list.prepend(b); });
add('Loaded');
let more = false;
addEventListener('scroll', () => { if (!more && scrollY > 500) { more = true; add('More'); } });
</script>`;

/**
 * Logs each mouse event its button hears as `type:b<button>:d<detail>:` and
 * the keys held (c, s, a, m), whether the event is trusted and the pointer
 * that sent it (`p-` for a plain mouse event), in `log`, and tells the page
 * that frames it.
 */
const CLICK_PROBE = `<!doctype html><title>Click probe</title>
<button id=target style="width:200px;height:80px">Target</button>
<script>
window.log = [];
for (const type of ['mousedown', 'mouseup', 'click', 'auxclick', 'dblclick', 'contextmenu']) target.addEventListener(type, event => {
  const entry = type + ':b' + event.button + ':d' + event.detail + ':c' + +event.ctrlKey + 's' + +event.shiftKey + 'a' + +event.altKey + 'm' + +event.metaKey + ':t' + +event.isTrusted + ':p' + (event.pointerType ? event.pointerType + event.pointerId : '-');
  log.push(entry);
  if (parent !== window) parent.postMessage(entry, '*');
  if (type === 'contextmenu') event.preventDefault();
});
</script>`;

/**
 * agent-browser 0.43's own case for snapshot hints: icon buttons with no name,
 * an image link, two fields named Email and two rows' Edit controls, beside a
 * Save button and an Archive control nothing else is named like.
 */
const HINTS = `<!doctype html><title>Hints</title>
<a href="/cart"><img src="/img/cart.png" width=16 height=16></a>
<ul><li>Blue mug
<button><svg width="16" height="16"><use href="#icon-trash"/></svg></button>
<button><i class="fa fa-heart"></i></button>
<button id="edit-btn"><img src="/img/pencil.png" width=16 height=16></button>
</li></ul>
<input type="email" name="login-email" placeholder="Email">
<label>Email <input type="email" name="newsletter-email"></label>
<button>Save</button>
<ul id=invoices><li>Invoice 1 <div onclick="void 0">Edit</div></li><li>Invoice 2 <div onclick="void 0">Edit</div></li></ul>
<div onclick="void 0">Archive</div>`;

/** Register an independent loopback site and fresh core hooks for each browser test file. */
// Lists a page builds itself, controls input cannot reach for a reason, and buttons a script renders again.
const LISTS = `<!doctype html><title>Lists</title>
<style>[role=listbox]{border:1px solid;margin:4px 0} [role=option]{padding:2px}</style>
<button id=fruit role=combobox aria-haspopup=listbox aria-expanded=false>Pick a fruit</button>
<ul role=listbox aria-label=Sizes aria-multiselectable=true><li role=option aria-selected=false>Small</li><li role=option aria-selected=false>Large</li></ul>
<div id=hidden-parent style="display:none"><button>Lost</button></div>
<button style="visibility:hidden">Ghost</button>
<details><summary>More</summary><button>Inside</button></details>
<fieldset disabled><button>Locked</button></fieldset>
<button aria-disabled=true onclick="document.title='soft clicked'">Soft</button>
<a href="#main" style="position:absolute;left:-9999px">Skip</a>
<div id=clip style="height:30px;overflow:clip;margin-bottom:80px"><div style="height:60px"></div><button>Clipped</button></div>
<div id=again><button onclick="document.title='saved'">Save</button></div>
<button id=redraw onclick="window.first ??= again.firstElementChild; again.innerHTML=again.innerHTML">Redraw</button>
<input id=search role=combobox aria-expanded=true aria-controls=found onclick="this.setAttribute('aria-expanded', String(this.getAttribute('aria-expanded') !== 'true'))"><ul id=found role=listbox></ul>
<button id=loose role=combobox onclick="this.after(Object.assign(document.createElement('ul'), { role: 'listbox', innerHTML: '<li role=option>Pear</li>' }))">Loose</button>

<div id=twice><button>Edit</button></div>
<button id=double onclick="twice.innerHTML='<button>Edit</button><button>Edit</button>'">Double</button>
<script>
const fruit = document.getElementById('fruit');
fruit.onclick = () => {
  if (document.getElementById('fruits')) return;
  // Drawn at the end of the page, as a portal draws it, after a moment.
  setTimeout(() => {
    const list = document.createElement('ul');
    list.id = 'fruits'; list.setAttribute('role', 'listbox');
    for (const [name, disabled] of [['Apple', false], ['Banana', true], ['Cherry\\u00a0pie', false]]) {
      const item = document.createElement('li');
      item.setAttribute('role', 'option'); item.textContent = name; item.dataset.value = name.slice(0, 1).toLowerCase();
      if (disabled) item.setAttribute('aria-disabled', 'true');
      item.onclick = () => { if (disabled) return; fruit.textContent = name; fruit.setAttribute('aria-expanded', 'false'); fruit.removeAttribute('aria-controls'); list.remove(); };
      list.append(item);
    }
    document.body.append(list);
    fruit.setAttribute('aria-controls', 'fruits'); fruit.setAttribute('aria-expanded', 'true');
  }, 150);
};
const many = document.createElement('ul');
many.setAttribute('role', 'listbox'); many.setAttribute('aria-label', 'Many');
for (let i = 1; i <= 230; i++) many.append(Object.assign(document.createElement('li'), { role: 'option', textContent: 'Item ' + i }));
document.body.append(many);
for (const option of document.querySelectorAll('[aria-label=Sizes] [role=option]')) option.onclick = () => option.setAttribute('aria-selected', String(option.getAttribute('aria-selected') !== 'true'));
</script>`;

export function createBrowserFixture() {
  const real = findChromium().path ? test : test.skip;
  let site: ReturnType<typeof Bun.serve>;
  const laterGate = () => {
    let release!: () => void, complete!: () => void;
    const response = new Promise<void>(resolve => { release = resolve; });
    const done = new Promise<void>(resolve => { complete = resolve; });
    return { response, done, release, complete };
  };
  let later = laterGate();
  /** The user agent of the last request for each path: what a site sees. */
  const agents = new Map<string, string | null>();
  /**
   * The full version list a request sent as a client hint, by path and query, once `/asks-hints` asked for it:
   * the detailed hint Chrome fills on every system, where the platform version is empty on Linux.
   */
  const clientHints = new Map<string, string | null>();
  /** How many freezes of an `/animated` page have landed: the page says so from its `freeze` event. */
  let freezes = 0;
  beforeAll(() => {
    site = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: request => {
      const path = new URL(request.url).pathname;
      agents.set(path, request.headers.get('user-agent'));
      clientHints.set(`${path}${new URL(request.url).search}`, request.headers.get('sec-ch-ua-full-version-list'));
      if (path === '/') return new Response(PAGE, { headers: { 'content-type': 'text/html' } });
      // A site that asks for the detailed client hints, as sign-in pages do: every later request of this origin carries them.
      if (path === '/asks-hints') return new Response('<!doctype html><title>Asks hints</title><img src="/asks-hints/image">', { headers: { 'content-type': 'text/html', 'accept-ch': 'Sec-CH-UA-Platform-Version, Sec-CH-UA-Full-Version-List, Sec-CH-UA-Arch' } });
      if (path === '/shop') return new Response(SHOP, { headers: { 'content-type': 'text/html' } });
      if (path === '/rows') return new Response(ROWS, { headers: { 'content-type': 'text/html' } });
      if (path === '/app') return new Response(APP, { headers: { 'content-type': 'text/html' } });
      if (path === '/widgets') return new Response(WIDGETS, { headers: { 'content-type': 'text/html' } });
      if (path === '/late') return new Response(LATE, { headers: { 'content-type': 'text/html' } });
      if (path === '/click-probe') return new Response(CLICK_PROBE, { headers: { 'content-type': 'text/html' } });
      if (path === '/hints') return new Response(HINTS, { headers: { 'content-type': 'text/html' } });
      if (path === '/lists') return new Response(LISTS, { headers: { 'content-type': 'text/html' } });
      // A long list of icon buttons, then a frame of another site with ten named ones: hints must leave the frame its share.
      if (path === '/crowded') return new Response(`<title>Crowded</title><ul>${Array.from({ length: 550 }, (_, i) => `<li>Row ${i + 1} of the long list of things to sort <button><i class="fa-solid fa-trash-can"></i></button></li>`).join('')}</ul><iframe src="http://localhost:${new URL(request.url).port}/ten" style="width:400px;height:300px"></iframe>`, { headers: { 'content-type': 'text/html' } });
      if (path === '/ten') return new Response(`<title>Ten</title>${Array.from({ length: 10 }, (_, i) => `<button>Frame ${i + 1}</button>`).join('')}`, { headers: { 'content-type': 'text/html' } });
      // A frame of the same origin, walked with its page: a name its page also has is still its own.
      if (path === '/hint-frames') return new Response('<title>Hint frames</title><button id="save-main">Save</button><iframe title="Drafts" srcdoc="<button id=save-frame>Save</button><ul><li>Draft <button>Delete</button></li><li>Final <button>Delete</button></li></ul>"></iframe>', { headers: { 'content-type': 'text/html' } });
      // The same refused page at an address Chrome shows half unescaped: `café bio 100%25`.
      if (path === '/page-health' || path === '/caf%C3%A9%20bio%20100%25') return new Response('<title>Restricted</title><script async src="/unavailable.js"></script><script async src="http://localhost:1/tracker.js"></script><script async src="/to-tracker.js"></script>', { status: 403, headers: { 'content-type': 'text/html' } });
      if (path === '/to-tracker.js') return Response.redirect('http://localhost:1/redirected.js', 302);
      if (path === '/unavailable.js') return later.response.then(() => new Response('', { status: 503 }));
      // An answer that takes longer than a fixed pause after a click would wait.
      if (path === '/slow') return Bun.sleep(500).then(() => new Response('loaded'));
      if (path === '/api/items') return (request.method === 'POST' ? request.json() as Promise<{ query?: string }> : Promise.resolve({ query: undefined }))
        .then(body => Response.json({ items: ['red', 'blue'], query: body.query ?? null, next: 'cursor-2', sessionToken: 'tok-999' }));
      if (path === '/go') return Response.redirect(`http://127.0.0.1:${site.port}/shop`, 302);
      if (path === '/sign-in') return new Response(null, { status: 302, headers: { location: '/app?access_token=tok-777&page=2' } });
      if (path === '/api/fail') return Response.json({ error: 'the shelf is empty' }, { status: 500 });
      // A reply longer than network detail shows, sent as text after a space.
      if (path === '/api/huge') return new Response('z'.repeat(3_000_000), { headers: { 'content-type': 'text/plain' } });
      if (path === '/api/big') return new Response(` ${JSON.stringify({ sessionToken: 'tok-big', rows: 'y'.repeat(60_000) })}`, { headers: { 'content-type': 'text/plain' } });
      if (path === '/later') return later.response.then(() => new Response('released'));
      if (path === '/later/done') { later.complete(); return new Response('done'); }
      if (path === '/sent') return new Response(`<title>Sent</title><h1>Thanks ${new URL(request.url).searchParams.get('name')}</h1>`, { headers: { 'content-type': 'text/html' } });
      // A sign-in popup: it answers its opener, and closes itself on a click.
      if (path === '/popup') return new Response('<title>Popup</title>popup<button id="shut" onclick="if(event.isTrusted)window.close()">Done</button><script>if (opener) opener.postMessage("hello from " + location.search, "*")</script>', { headers: { 'content-type': 'text/html' } });
      // A frame whose button opens a sign-in popup: served from localhost, another site than the page's, it runs in a process of its own.
      if (path === '/frame-popup') return new Response('<title>Frame</title><button id="open" onclick="window.open(\'/popup?frame\', \'framed\')">Open popup</button>', { headers: { 'content-type': 'text/html' } });
      // Files a page offers for download: a script, and a program that names itself a picture.
      if (path === '/files') return new Response('<title>Files</title><a id="script" href="/download/tool.sh?token=secret">Script</a> <a id="saved" href="/download/notes.txt" download>Notes</a>', { headers: { 'content-type': 'text/html' } });
      // A frame of another site, so in another process, that downloads as soon as it loads.
      if (path === '/framed') return new Response(`<title>Framed</title><iframe src="http://localhost:${new URL(request.url).port}/autoload"></iframe>`, { headers: { 'content-type': 'text/html' } });
      if (path === '/autoload') return new Response('<a id="s" href="/download/tool.sh">Script</a><script>setTimeout(() => s.click(), 300)</script>', { headers: { 'content-type': 'text/html' } });
      if (path === '/download/tool.sh') return new Response(DOWNLOAD_SCRIPT, { headers: { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment; filename="tool.sh"' } });
      if (path === '/download/notes.txt') return new Response('plain notes\n', { headers: { 'content-type': 'text/plain' } });
      if (path === '/download/report.png') return new Response(DOWNLOAD_PROGRAM, { headers: { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment; filename="../report.png"' } });
      // Draws `hz` times a second, like a video or an animation slower than the screen.
      if (path === '/ticking') return new Response(`<title>Ticking</title><div id=box style="width:80px;height:80px;background:red;position:absolute"></div><script>let x=0;setInterval(()=>{x=(x+7)%600;box.style.left=x+"px"},${1000 / Number(new URL(request.url).searchParams.get('hz') ?? 10)})</script>`, { headers: { 'content-type': 'text/html' } });
      // Animates every frame and every 16 ms; `gaps()` returns the longest pause of each since it was last called, the one still running included: a read right after a wake can run before the next frame.
      // It tells `/animated/frozen` when its freeze lands. With `busy`, it works that many ms as it is hidden, the way a loaded runner's renderer was still running it after the browser had answered the freeze.
      if (path === '/animated/frozen') { freezes++; return new Response(null, { status: 204 }); }
      if (path === '/animated') return new Response(`<title>Animated</title><script>let last=performance.now(),gap=0,tick=Date.now(),tickGap=0;const busy=${Number(new URL(request.url).searchParams.get('busy') ?? 0)};function draw(t){gap=Math.max(gap,t-last);last=t;requestAnimationFrame(draw)}requestAnimationFrame(draw);const ticked=()=>{const now=Date.now();tickGap=Math.max(tickGap,now-tick);tick=now};setInterval(ticked,16);document.addEventListener('visibilitychange',()=>{if(document.visibilityState!=='hidden'||!busy)return;for(const end=Date.now()+busy;Date.now()<end;);ticked()});document.addEventListener('freeze',()=>navigator.sendBeacon('/animated/frozen'));window.gaps=()=>{const r=[Math.round(Math.max(gap,performance.now()-last)),Math.max(tickGap,Date.now()-tick)];gap=0;tickGap=0;return r}</script>`, { headers: { 'content-type': 'text/html' } });
      if (path === '/moving') return new Response('<title>Moving</title><div id=box style="width:80px;height:80px;background:red;position:absolute"></div><script>let x=0;setInterval(()=>{x=(x+7)%600;box.style.left=x+"px"},16)</script>', { headers: { 'content-type': 'text/html' } });
      return new Response('missing', { status: 404 });
    } });
  });
  afterAll(() => site.stop(true));
  const url = (path = '/') => `http://127.0.0.1:${site.port}${path}`;

  let harness: TestCore, owner: CoreClient, agent: CoreClient, threadId: string;
  let opened: { harness?: TestCore; owner?: CoreClient; agent?: CoreClient } = {};
  const hosts = new Set<() => Promise<void>>();
  let failures = new CoreFailures();
  beforeEach(async () => {
    later.release();
    later = laterGate();
    opened = {};
    failures = new CoreFailures();
    opened.harness = harness = await startTestCore();
    const record = harness.core.logs.record.bind(harness.core.logs);
    harness.core.logs.record = (level, message, context = {}, at) => {
      failures.record(message, context.event);
      record(level, message, context, at);
    };
    opened.owner = owner = await harness.connect();
    ({ threadId } = await echoThread(harness, owner));
    opened.agent = agent = await connect(harness.url, harness.core.agents.tokenFor(threadId), { client: { name: 'boite-cli', version: 'test' } });
  });
  // The 60 s a browser shutdown hook gets (docs/internals/development.md), after up to `SLEEP_LATE_MS` for a stalled sleep step's late answer.
  afterEach(async () => {
    later.release();
    const errors: unknown[] = [];
    try {
      if (!await failures.settle()) failures.lines.push(`a stalled sleep step's page did not answer within ${SLEEP_LATE_MS / 1000} s of the test's end`);
    } catch (error) { errors.push(error); }
    for (const failure of failures.lines) console.error(`core: ${failure}`);
    for (const close of hosts) {
      try { await close(); } catch (error) { errors.push(error); }
    }
    try { opened.agent?.close(); } catch (error) { errors.push(error); }
    try { opened.owner?.close(); } catch (error) { errors.push(error); }
    try { await opened.harness?.stop(); } catch (error) { errors.push(error); }
    if (errors.length) throw new AggregateError(errors, 'browser fixture cleanup failed');
  }, 60_000 + SLEEP_LATE_MS);

  const evaluate = async (expression: string, tabId?: string) =>
    (await agent.call('browser.command', { threadId, ...(tabId ? { tabId } : {}), action: { kind: 'evaluate', expression } })).value;

  /**
   * A stand-in for the desktop app hosting the agent's tabs: it relays every
   * DevTools message verbatim to a Chromium of its own over a WebSocket, which
   * answers as the app's webviews would. The app's own translation (one webview
   * per target) is tested in the UI; this is the core's side of the relay.
   * With `hold`, the core's messages reach Chromium, in order, only once it settles.
   * A test that stops Chromium asks for `ownSession`, so that it is not a stopped member of the runner's process group.
   */
  async function fakeHost(name = 'shell', extraArgs: string[] = [], hold?: Promise<void>, ownSession = false) {
    const dir = mkdtempSync(join(tmpdir(), 'boite-host-'));
    let browser: Bun.Subprocess | undefined, socket: TextSocket | undefined, app: CoreClient | undefined;
    let closing: Promise<void> | undefined;
    const close = () => closing ??= (async () => {
      const errors: unknown[] = [];
      const attempt = (action: () => void) => { try { action(); } catch (error) { errors.push(error); } };
      let stuck: ReturnType<typeof setTimeout> | undefined;
      try {
        attempt(() => app?.close());
        if (browser) {
          if (browser.exitCode === null) {
            // Browser.close lets Chromium's helpers release the profile before removal.
            // One that ignored it can ignore SIGTERM as well, and its exit is awaited without a limit.
            stuck = setTimeout(() => attempt(() => browser!.kill('SIGKILL')), 10_000);
            attempt(() => {
              if (socket?.open) socket.send(JSON.stringify({ id: 2 ** 31 - 1, method: 'Browser.close', params: {} }));
              else browser!.kill();
            });
          }
          try { await browser.exited; } catch (error) { errors.push(error); }
        }
      } finally {
        clearTimeout(stuck);
        attempt(() => socket?.close());
        attempt(() => rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }));
        hosts.delete(close);
      }
      if (errors.length) throw new AggregateError(errors, 'desktop browser host cleanup failed');
    })();
    // Register from the first allocation: setup and a caller failing before its try both own cleanup.
    hosts.add(close);
    try {
      const args = chromiumArgs(dir, 'linux').filter(arg => arg !== '--remote-debugging-pipe');
      const started = browser = Bun.spawn([findChromium().path!, ...args, '--remote-debugging-port=0', '--remote-debugging-address=127.0.0.1', ...extraArgs], { stdout: 'ignore', stderr: 'pipe', detached: ownSession });
      // Chromium blocks on a full pipe, so it is read to the end; the tail says why a browser exited at once.
      let stderrTail = '';
      void (async () => { for await (const chunk of started.stderr.pipeThrough(new TextDecoderStream())) stderrTail = (stderrTail + chunk).slice(-2000); })().catch(() => {});
      // The first Chromium of a file on a loaded runner has spent the default 20 s (Windows and Linux CI, 2026-11).
      const endpoint = await waitForEndpoint(dir, started.exited, 60_000).catch(async (error: unknown) => {
        const exited = started.exitCode === null ? 'still running' : `exit code ${started.exitCode}, signal ${started.signalCode ?? 'none'}`;
        throw new Error(`${error instanceof Error ? error.message : String(error)} (${exited}); stderr: ${stderrTail.trim() || '(empty)'}`, { cause: error });
      });
      // Bun's own WebSocket client closes sound devtools streams with 1002 (src/ws-client.ts).
      const connectedSocket = socket = await TextSocket.connect(endpoint, 10_000)
        .catch((error: unknown) => { throw new Error(`could not open the desktop browser DevTools socket: ${error instanceof Error ? error.message : String(error)}`, { cause: error }); });
      // With a download still running, Chrome on macOS answers Browser.close, then waits in a native dialog for someone to
      // confirm, and ignores SIGTERM. Refused, no download runs, nor lands in the Downloads folder of whoever runs the tests.
      connectedSocket.send(JSON.stringify({ id: 2 ** 31 - 2, method: 'Browser.setDownloadBehavior', params: { behavior: 'deny' } }));
      const connectedApp = app = await connect(harness.url, harness.token, { client: { name, version: 'test' } });
      const relayed: string[] = [];
      connectedApp.on('browser.hostMessage', ({ profile, message }) => {
        relayed.push(profile);
        if (hold) void hold.then(() => connectedSocket.send(message));
        else connectedSocket.send(message);
      });
      connectedSocket.onMessage(text => void connectedApp.call('browser.hostReply', { profile: 'default', messages: [text] }).catch(() => {}));
      return { app: connectedApp, relayed, process: started, close };
    } catch (error) {
      try { await close(); }
      catch (cleanupError) { throw new AggregateError([error, cleanupError], 'desktop browser host setup and cleanup failed', { cause: error }); }
      throw error;
    }
  }

  return {
    real, url, evaluate, fakeHost, agents, clientHints,
    releaseLaterDialog() { later.release(); },
    laterDialogDone() { return later.done; },
    frozen() { return freezes; },
    get harness() { return harness; },
    get owner() { return owner; },
    get agent() { return agent; },
    get threadId() { return threadId; },
  };
}

/**
 * A frame of a tab. While the core says that its page is loading, this asks again, as a viewer does.
 * One answer takes up to 9 s when Chrome draws nothing: on a busy Mac, 15 s held two of them and gave up on a page still loading.
 */
export async function seen(client: CoreClient, asked: RpcParams<'browser.remoteFrame'>): Promise<RemoteBrowserFrame> {
  for (const deadline = Date.now() + 60_000; ; ) {
    try {
      const frame = await client.call('browser.remoteFrame', asked);
      if ('unchanged' in frame) throw new Error(`expected a frame, got unchanged ${frame.id}`);
      return frame;
    } catch (error) {
      if (rpcErrorOf(error)?.message !== 'the page is loading; ask for the next frame' || Date.now() > deadline) throw error;
      await Bun.sleep(125); // Requests on one connection must be at least 120 ms apart.
    }
  }
}

/** The pixel size a JPEG declares in its start-of-frame segment. */
export function jpegSize(base64: string): { width: number; height: number } {
  const bytes = Buffer.from(base64, 'base64');
  expect([bytes[0], bytes[1]]).toEqual([0xff, 0xd8]);
  for (let at = 2; at < bytes.length;) {
    const marker = bytes[at + 1]!, length = bytes.readUInt16BE(at + 2);
    if (marker >= 0xc0 && marker <= 0xc2) return { height: bytes.readUInt16BE(at + 5), width: bytes.readUInt16BE(at + 7) };
    at += 2 + length;
  }
  throw new Error('no JPEG frame header');
}
