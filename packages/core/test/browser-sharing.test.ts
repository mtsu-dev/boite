import { expect } from 'bun:test';
import { connect } from '../src/client.ts';
import { renderScale } from '../src/browser/chromium.ts';
import { createBrowserFixture, jpegSize, seen } from './browser/fixture.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real, url, evaluate } = browserFixture;

real('a viewer watching while the agent changes the page size never puts the old size back', async () => {
  const { owner, agent, threadId } = browserFixture;
  // A page that keeps drawing: the screencast sends a picture only when Chrome draws one, and on macOS a still page draws few while it is resized.
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  await owner.call('threads.subscribe', { threadId });
  // The panel on the browser's own machine pulls shrunken frames the whole time.
  let watching = true, frames = 0;
  const watch = (async () => {
    while (watching) {
      await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 300, quality: 40 }).then(() => { frames++; }, () => {});
      await Bun.sleep(125);
    }
  })();
  try {
    // The race needs frames actually taken while the sizes change. Six rounds take 0.4 s on a fast machine,
    // less than three of the watcher's pulls, so the sizes keep changing until three frames came in.
    for (let round = 0; round < 6 || (frames < 3 && round < 60); round++) {
      await agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro' } });
      expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([393, 852]);
      await agent.call('browser.command', { threadId, tabId, action: { kind: 'preset', preset: 'iphone-15-pro', orientation: 'landscape' } });
      expect(await evaluate('[innerWidth, innerHeight]', tabId)).toEqual([852, 393]);
    }
  } finally { watching = false; await watch; }
  expect(frames).toBeGreaterThan(2);
}, 150_000);

real('a viewer on another device watches and drives the tab, and hears it come and go', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try {
    expect(await thrown(phone.call('browser.remoteStatus', { threadId }))).toThrow('subscribe');
    await phone.call('threads.subscribe', { threadId });
    expect(await phone.call('browser.remoteStatus', { threadId })).toEqual({ live: false, tabs: [], available: true });
    // A cold browser start can take longer than the default wait on a slow runner.
    const shown = phone.next('browser.remoteChanged', event => event.threadId === threadId && event.live, 30_000);
    const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
    expect((await shown).tabs[0]).toMatchObject({ tabId, profile: 'default', active: true });
    expect(await thrown(phone.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'private' } }))).toThrow('owner only');
    const frame = await seen(phone, { threadId });
    expect(frame).toMatchObject({ tabId, title: 'Fixture', url: url() });
    // Asked for without a width, a frame has every pixel the browser drew: two for each CSS pixel on a GPU, one in software.
    expect(jpegSize(frame.base64)).toEqual({ width: frame.width * renderScale(), height: frame.height * renderScale() });
    await Bun.sleep(150);
    // A narrow viewer gets a frame no wider than it shows, of the same page.
    const small = await seen(phone, { threadId, tabId, maxWidth: 400, quality: 40 });
    expect(jpegSize(small.base64).width).toBe(400);
    expect([small.width, small.height]).toEqual([frame.width, frame.height]);
    expect(await thrown(phone.call('browser.remoteInput', { threadId, frameId: 'unknown', input: { kind: 'key', key: 'Enter' } }))).toThrow('refresh');
    expect(await thrown(phone.call('browser.remoteInput', { threadId, frameId: small.id, input: { kind: 'tap', x: .5, y: .5, width: small.width + 1, height: small.height } }))).toThrow('viewport');
    // The button spans 100..300 × 100..180 CSS pixels.
    await phone.call('browser.remoteInput', { threadId, frameId: small.id, input: { kind: 'tap', x: 200 / small.width, y: 140 / small.height, width: small.width, height: small.height } });
    expect(await evaluate('document.title')).toBe('clicked');
    // The tab is the viewer's now: the agent's clicks and keys keep off it, its reads still answer, and its active tab stays.
    expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'press', key: 'Tab' } }))).toThrow(`the user is using browser tab ${tabId}`);
    expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'close' } }))).toThrow(`the user is using browser tab ${tabId}`);
    // Claiming to be the panel changes nothing: only the owner's own call is the user's.
    expect(await thrown(agent.call('browser.command', { threadId, tabId, action: { kind: 'close', manual: true } }))).toThrow(`the user is using browser tab ${tabId}`);
    expect((await agent.call('browser.command', { threadId, tabId, action: { kind: 'snapshot' } })).value).toBeDefined();
    // A computer's keyboard, mouse and clipboard: keys as key events, a paste, a selection read back.
    await Bun.sleep(150);
    let live = await seen(phone, { threadId, tabId });
    // A frame takes input for 5 s; a viewer shows a newer one long before that, so this one does too.
    const current = async () => {
      if (Date.now() - live.at > 1500) { await Bun.sleep(150); live = await seen(phone, { threadId, tabId }); }
      return live.id;
    };
    const act = async (input: Parameters<typeof phone.call<'browser.remoteInput'>>[1]['input']) => phone.call('browser.remoteInput', { threadId, frameId: await current(), input });
    const selection = async () => phone.call('browser.remoteSelection', { threadId, frameId: await current() });
    const at = (x: number, y: number) => ({ x: x / live.width, y: y / live.height, width: live.width, height: live.height });
    await evaluate('window.keys = []; addEventListener("keydown", e => keys.push(e.key))');
    await act({ kind: 'tap', ...at(150, 230) });
    await act({ kind: 'press', keys: ['h', 'i', 'Space', 'A', 'x', 'Backspace'] });
    expect(await evaluate('document.querySelector("#name").value')).toBe('hi A');
    expect(await evaluate('keys.join(",")')).toBe('h,i, ,A,x,Backspace');
    await act({ kind: 'text', text: ' é\u{1F600} pasted' });
    expect(await evaluate('document.querySelector("#name").value')).toBe('hi A é\u{1F600} pasted');
    expect(await selection()).toEqual({ text: '', truncated: false });
    await act({ kind: 'select-all' });
    expect(await selection()).toEqual({ text: 'hi A é\u{1F600} pasted', truncated: false });
    // A double click selects the word under it, and a key replaces the selection.
    await act({ kind: 'tap', ...at(104, 230) });
    await act({ kind: 'tap', ...at(104, 230), count: 2 });
    expect((await selection()).text.trim()).toBe('hi');
    await act({ kind: 'press', keys: ['Delete'] });
    expect(String(await evaluate('document.querySelector("#name").value')).trim()).toBe('A é\u{1F600} pasted');
    // A drag selects page text; a password field's selection is never read.
    await act({ kind: 'drag', from: { x: 100 / live.width, y: 369 / live.height }, to: { x: 480 / live.width, y: 369 / live.height }, width: live.width, height: live.height });
    expect((await selection()).text).toBe('Select these words');
    // The viewer's own mouse, sent as it moves: the page sees each point of the path, hovering then held,
    // and a release on a frame newer than the press, as a captcha's puzzle piece needs.
    await evaluate('getSelection().removeAllRanges(); window.trail = []; addEventListener("mousemove", e => trail.push([e.buttons, Math.round(e.clientX)]))');
    await act({ kind: 'pointer', action: 'move', ...at(60, 369), buttons: 0 });
    await act({ kind: 'pointer', action: 'down', ...at(100, 369) });
    for (const x of [170, 260, 390]) await act({ kind: 'pointer', action: 'move', ...at(x, 369), buttons: 1 });
    await Bun.sleep(150);
    live = await seen(phone, { threadId, tabId });
    await act({ kind: 'pointer', action: 'up', ...at(480, 369) });
    expect((await selection()).text).toBe('Select these words');
    expect(await evaluate('JSON.stringify(trail)')).toBe(JSON.stringify([[0, 60], [0, 100], [1, 170], [1, 260], [1, 390]]));
    expect(await thrown(act({ kind: 'pointer', action: 'move', ...at(10, 10), buttons: 2 as 1 }))).toThrow('buttons');
    // A held button is let go even after the viewer's frames expired, and when the viewer leaves mid-drag;
    // a release with nothing held still needs a live frame.
    await evaluate('getSelection().removeAllRanges(); window.ups = []; addEventListener("mouseup", e => ups.push(Math.round(e.clientX)))');
    const release = (frameId: string) => phone.call('browser.remoteInput', { threadId, frameId, input: { kind: 'pointer', action: 'up', ...at(10, 10) } });
    expect(await thrown(release('expired'))).toThrow('refresh');
    await act({ kind: 'pointer', action: 'down', ...at(100, 369) });
    await act({ kind: 'pointer', action: 'move', ...at(220, 369), buttons: 1 });
    await release('expired');
    expect(await evaluate('JSON.stringify(ups)')).toBe('[220]');
    // A press on selected text would start a native drag, which swallows the release.
    await evaluate('getSelection().removeAllRanges()');
    // A viewer that leaves holding the button, or while its press is still on the way, lets go of the page.
    const leave = async (x: number, pressing: boolean) => {
      const tablet = await connect(harness.url, '', { grant: (await owner.call('pairing.grant', {})).grant, client: { name: 'pwa', version: 'test' } });
      await tablet.call('threads.subscribe', { threadId });
      await Bun.sleep(150);
      const held = await seen(tablet, { threadId, tabId });
      const count = Number(await evaluate('ups.length'));
      // A busy page holds the press's read of it while the viewer goes.
      if (pressing) await evaluate('setTimeout(() => { const t = Date.now(); while (Date.now() - t < 600); })');
      const press = tablet.call('browser.remoteInput', { threadId, frameId: held.id, input: { kind: 'pointer', action: 'down', x: x / held.width, y: 369 / held.height, width: held.width, height: held.height } });
      if (pressing) { void press.catch(() => {}); await Bun.sleep(100); } else await press;
      tablet.close();
      for (let i = 0; i < 50 && Number(await evaluate('ups.length')) <= count; i++) await Bun.sleep(100);
    };
    await leave(100, false);
    await leave(120, true);
    expect(await evaluate('JSON.stringify(ups)')).toBe('[220,100,120]');
    // A viewer that switches tabs mid-drag lets go on the tab it pressed, not on the one it shows now.
    await act({ kind: 'pointer', action: 'down', ...at(140, 369) });
    const other = (await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } })).tabId;
    await evaluate('window.ups = []; addEventListener("mouseup", e => ups.push(Math.round(e.clientX)))', other);
    await Bun.sleep(150);
    const onOther = await seen(phone, { threadId, tabId: other });
    await phone.call('browser.remoteInput', { threadId, frameId: onOther.id, input: { kind: 'pointer', action: 'up', x: 300 / onOther.width, y: 369 / onOther.height, width: onOther.width, height: onOther.height } });
    expect(await evaluate('JSON.stringify(ups)', other)).toBe('[]');
    // The viewer just drove it, so the panel's ×, not the agent, closes it.
    await owner.call('browser.command', { threadId, tabId: other, action: { kind: 'close', manual: true } });
    expect(await evaluate('JSON.stringify(ups)', tabId)).toBe('[220,100,120,140]');
    await evaluate('document.querySelector("#name").type = "password"');
    await act({ kind: 'tap', ...at(150, 230) });
    await act({ kind: 'select-all' });
    expect(await evaluate('document.querySelector("#name").selectionEnd > 0')).toBe(true);
    expect(await selection()).toEqual({ text: '', truncated: false });
    expect(await thrown(act({ kind: 'press', keys: ['Hyper+a'] }))).toThrow('remote press');
    expect(await thrown(phone.call('browser.remoteSelection', { threadId, frameId: 'unknown' }))).toThrow('refresh');
    expect(await thrown(phone.call('browser.remoteInput', { threadId, frameId: small.id, input: { kind: 'navigate', url: 'javascript:alert(1)' } }))).toThrow('HTTP');
    // A viewer never gets the agent's own command, which can run scripts.
    expect(await thrown(phone.call('browser.command', { threadId, action: { kind: 'evaluate', expression: '1' } }))).toThrow();
    const gone = phone.next('browser.remoteChanged', event => event.threadId === threadId && !event.live, 30_000);
    await owner.call('threads.archive', { threadId });
    expect((await gone).tabs).toEqual([]);
  } finally { phone.close(); }
}, 150_000);

real('a tap on a <select> answers its options for the viewer to draw, since Chrome draws its own list outside every frame', async () => {
  const { owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await owner.call('threads.subscribe', { threadId });
  const frame = await seen(owner, { threadId, tabId });
  await evaluate('window.changes = []; document.querySelector("#day").addEventListener("change", e => changes.push(e.target.value))', tabId);
  // The list spans 100..220 × 420..452 CSS pixels.
  const on = { x: 160 / frame.width, y: 436 / frame.height, width: frame.width, height: frame.height };
  const reply = await owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'tap', ...on } });
  expect(reply.picker).toMatchObject({ selected: 1, options: [{ label: '1' }, { label: '20' }, { label: '21', disabled: true }, { label: '22', hidden: true }, { label: 'Thirty', group: 'Late' }] });
  const rect = reply.picker!.rect;
  expect([rect.x * frame.width, rect.y * frame.height, rect.width * frame.width, rect.height * frame.height].map(Math.round)).toEqual([100, 420, 120, 32]);
  expect(await evaluate('document.activeElement.id', tabId)).toBe('day');
  expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'choose', ...on, index: 2, label: '21' } }))).toThrow('option');
  // A list the page rewrote while the viewer showed it: the option at that index reads otherwise.
  await evaluate('document.querySelector("#day").options[0].text = "Zero"', tabId);
  expect(await thrown(owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'choose', ...on, index: 0, label: '1' } }))).toThrow('the list changed');
  await owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'choose', ...on, index: 4, label: 'Thirty' } });
  expect(await evaluate('[document.querySelector("#day").value, changes.join()]', tabId)).toEqual(['30', '30']);
  // Anywhere else a tap stays a click.
  expect(await owner.call('browser.remoteInput', { threadId, frameId: frame.id, input: { kind: 'tap', x: 200 / frame.width, y: 140 / frame.height, width: frame.width, height: frame.height } })).toEqual({ ok: true });
  expect(await evaluate('document.title', tabId)).toBe('clicked');
}, 150_000);

real('a viewer of a still page gets no new picture until the page draws, and the frame it holds stays usable', async () => {
  const { owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url() } });
  await owner.call('threads.subscribe', { threadId });
  // A shrunk frame: Chrome scaled a captured clip differently on each capture, so a still page never looked still.
  let held = await seen(owner, { threadId, tabId, maxWidth: 400 });
  expect(jpegSize(held.base64).width).toBe(400);
  // The core refuses a viewer's requests closer than 120 ms apart, and a running screencast answers the first one faster.
  await Bun.sleep(150);
  // Chrome on macOS draws the freshly loaded page once more: the viewer holds the picture after which nothing comes.
  for (let settle = 0; settle < 10; settle++) {
    const next = await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, after: held.id });
    if ('unchanged' in next) break;
    held = next;
    await Bun.sleep(150);
  }
  const started = Date.now();
  for (let i = 0; i < 6; i++) {
    expect(await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, after: held.id })).toMatchObject({ unchanged: true, id: held.id, tabId });
  }
  // Six answers, each after a second of waiting: past the 5 s a frame is valid for input when nobody refreshes it.
  expect(Date.now() - started).toBeGreaterThan(5000);
  await owner.call('browser.remoteInput', { threadId, frameId: held.id, input: { kind: 'tap', x: 200 / held.width, y: 140 / held.height, width: held.width, height: held.height } });
  expect(await evaluate('document.title')).toBe('clicked');
  // The click drew the pressed button and back; the next picture shows the page as it now is.
  await evaluate('document.body.style.background = "rgb(200, 30, 30)"');
  let shown = held.id, base64 = held.base64;
  const until = Date.now() + 3000;
  while (base64 === held.base64 && Date.now() < until) {
    const next = await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 400, after: shown });
    if (!('unchanged' in next)) { shown = next.id; base64 = next.base64; }
    await Bun.sleep(150);
  }
  expect(base64).not.toBe(held.base64);
}, 150_000);

real('two viewers of one tab each get frames as wide and as light as they asked', async () => {
  const { harness, owner, agent, threadId } = browserFixture;
  const { tabId } = await agent.call('browser.command', { threadId, action: { kind: 'open', url: url('/moving') } });
  await owner.call('threads.subscribe', { threadId });
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try {
    await phone.call('threads.subscribe', { threadId });
    // The desktop panel and a phone on a slow link watch the same tab at once.
    for (let round = 0; round < 3; round++) {
      const [wide, narrow] = await Promise.all([
        seen(owner, { threadId, tabId, maxWidth: 800, quality: 80 }),
        seen(phone, { threadId, tabId, maxWidth: 400, quality: 30 }),
      ]);
      expect(jpegSize(wide.base64).width).toBe(800);
      expect(jpegSize(narrow.base64).width).toBe(400);
      // A quarter of the pixels at a lower quality: far fewer bytes, whatever the other viewer asked.
      expect(narrow.base64.length * 2).toBeLessThan(wide.base64.length);
      await Bun.sleep(150);
    }
  } finally { phone.close(); }
}, 150_000);
