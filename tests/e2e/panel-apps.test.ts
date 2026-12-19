import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { echoThread, startTestCore } from '../../packages/core/test/harness.ts';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';

const dir = join(import.meta.dir, '.artifacts', 'panel-apps');
let page: BrowserPage;
let origin: string;
let server: Awaited<ReturnType<typeof startUi>>;
beforeAll(async () => {
  mkdirSync(dir, { recursive: true });
  const port = await freePort();
  server = await startUi(port);
  origin = `http://127.0.0.1:${port}`;
  page = await BrowserPage.launch({ url: `${origin}/?fake=1&thread=t-trace&contactNotice=0` });
  await page.waitFor("window.__boiteTest?.workspace.active.openThread?.id === 't-trace'");
}, 60_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('a live core serves the isolated host and receives a versioned save from its nested app', async () => {
  const core = await startTestCore({ settings: { panelApps: true, browserOrigins: [origin] } });
  let live: BrowserPage | undefined;
  try {
    const owner = await core.connect();
    const { threadId } = await echoThread(core, owner);
    live = await BrowserPage.launch({ url: `${origin}/?core=${encodeURIComponent(core.url)}&token=${encodeURIComponent(core.token)}` });
    await live.click('[data-testid=confirm-ok]');
    await live.waitFor("window.__boiteTest?.workspace.active.connection === 'ready'", 30_000);
    await live.click(`[data-thread-id="${threadId}"]`);
    await live.waitFor(`window.__boiteTest.workspace.active.openThread?.id === '${threadId}'`);
    const saved = owner.next('panelApps.changed', e => e.threadId === threadId && e.change === 'data', 15_000);
    const app = await owner.call('panelApps.create', {
      threadId, name: 'Steps', mission: 'Count steps', state: 4,
      html: '<script>boiteApp.save(boiteApp.state + 1)</script>',
    });
    expect((await saved).id).toBe(app.id);
    expect(await owner.call('panelApps.read', { threadId, id: app.id })).toMatchObject({ state: 5, stateVersion: 2 });
  } finally { await live?.close(); await core.stop(); }
}, 60_000);

const style = `<style>
body{margin:0;padding:24px;color:var(--color-foreground);font:15px/1.5 system-ui}
small,p{color:var(--color-muted-foreground)}h1{font-size:26px;letter-spacing:-.04em;margin:4px 0 20px}
button{color:inherit;background:var(--color-surface-2);border:0;border-radius:var(--radius-md);padding:12px 16px;font:inherit}
svg{display:block;width:100%;margin:16px 0;color:var(--color-accent)}
</style>`;
const hike = style + `<small>Day hike / Saturday</small><h1>Lake circuit</h1>
<svg viewBox="0 0 320 180"><path d="M0 152L23 132 55 145 79 110 97 117 125 64 135 78 165 26 180 38 193 30 220 92 243 70 282 134 305 120 320 150V180H0Z" fill="currentColor" opacity=".17"/>
<path d="M0 152L23 132 55 145 79 110 97 117 125 64 135 78 165 26 180 38 193 30 220 92 243 70 282 134 305 120 320 150" fill="none" stroke="currentColor" stroke-width="2"/>
<circle cx="165" cy="26" r="5" fill="currentColor"/></svg>
<p>Ridge pass · 1,820 m</p><h2>12.6 km &nbsp; / &nbsp; 4 h 15</h2><p>Start at the north pier. Take the forest trail back before sunset.</p>
<script>top.postMessage({rendered:'route'}, '*')</script>`;
const tracker = style + `<small>Reading journal</small><h1>Across the sea</h1>
<div style="display:grid;grid-template-columns:repeat(6,1fr);gap:8px" id="grid"></div>
<h2 id="count"></h2><button onclick="boiteApp.save(boiteApp.state + 1)">Finish a chapter</button>
<script>
function paint(){
  grid.innerHTML = Array.from({length:24},(_,i)=>'<span style="display:grid;place-items:center;aspect-ratio:1;border-radius:var(--radius-sm);background:var(--color-'+(i<boiteApp.state?'accent-soft':'surface-2')+')">'+(i+1)+'</span>').join('');
  count.textContent = boiteApp.state + ' of 24 chapters';
}
paint(); boiteApp.subscribe(paint);
top.postMessage({rendered:'book',value:boiteApp.state}, '*')
</script>`;

test('isolated apps save only their own state, refresh code and disappear with the switch', async () => {
  await page.evaluate(`(async () => {
    window.demo = window.__boiteTest.workspace.active;
    window.callApp = (action, p) => demo.client.call('panelApps.' + action, {threadId:'t-trace', ...p});
    window.drawn = {};
    addEventListener('message', e => { if(e.data?.rendered) drawn[e.data.rendered] = e.data; });
    await demo.client.call('settings.set', {panelApps:true});
  })()`);
  await page.waitFor('demo.settings.panelApps');
  await page.screenshot(join(dir, 'before.png'));
  const probe = `<script>
    (async () => {
      let parentBlocked = false, storageBlocked = false, fetchBlocked = false;
      try { void top.document } catch { parentBlocked = true }
      try { void localStorage.length } catch { storageBlocked = true }
      try { await fetch('/panel-test') } catch { fetchBlocked = true }
      await boiteApp.save(9);
      const peerBlocked = !window.RTCPeerConnection && !window.webkitRTCPeerConnection;
      top.postMessage({rendered:'isolation',parentBlocked,storageBlocked,fetchBlocked,peerBlocked}, '*');
    })();
  </script>`;
  await page.evaluate(`(async () => {
    window.book = await callApp('create', {name:'Chapters', mission:'Track reading', html:${JSON.stringify(probe)}, state:8});
  })()`);
  await page.waitFor('drawn.isolation');
  expect(await page.evaluate('drawn.isolation')).toMatchObject({ parentBlocked: true, storageBlocked: true, fetchBlocked: true, peerBlocked: true });
  await page.evaluate(`callApp('update', {id:book.id, version:1, html:${JSON.stringify(tracker)}})`);
  await page.waitFor('drawn.book?.value === 9');
  await page.evaluate(`(async () => {
    window.route = await callApp('create', {name:'Trail', mission:'Plan the route', html:'<p>Map</p>'});
    await callApp('update', {id:route.id,version:1,html:${JSON.stringify(hike)}});
  })()`);
  await page.waitFor('drawn.route');
  expect(await page.evaluate('demo.panel.surfaces.filter(tab => tab.kind === "app").length')).toBe(2);
  await page.screenshot(join(dir, 'desktop.png'));
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.evaluate("delete drawn.book; callApp('open', {id:book.id})");
  await page.waitFor('drawn.book?.value === 9');
  await page.screenshot(join(dir, 'phone.png'));
  await page.evaluate("demo.client.call('settings.set',{panelApps:false})");
  await page.waitFor("!document.querySelector('.panel-frame') && !demo.panel.surfaces.some(tab => tab.kind === 'app')");
}, 60_000);
