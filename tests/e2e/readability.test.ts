import { mobileAction } from './lib/mobile.ts';
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { closeDisplayOptions, openProjectFilter, showThreadView } from './lib/views.ts';
import { openSteps } from './lib/steps.ts';
import { startUi } from './lib/ui.ts';
let server: { close(): Promise<void> };
let page: BrowserPage;
const id = (name: string) => `[data-testid="${name}"]`;
async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir,'.artifacts',`${name}.png`));
}
async function update(code: string) {
  await page.evaluate(`(async () => { const { workspace } = globalThis.__boiteTest; const store = workspace.active; const thread = store.openThread; ${code} })()`);
}
beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({url:`http://127.0.0.1:${port}/?fake=1&open=recent&machines=1`,windowSize:{width:1300,height:850}});
  await page.waitFor(`document.querySelector('[data-thread-id="t-trace"]')`);
  await page.click('[data-thread-id="t-trace"]');
}, 90000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('chat renders archive pictographs with a bundled fallback font', async () => {
  const prompt = 'Archived files 🗄 and card boxes 🗃';
  const bubble = '.user-text';
  await update(`thread.messages[0].parts = [{ type: 'text', text: ${JSON.stringify(prompt)} }];`);
  await page.waitFor(`(() => {
    const message = document.querySelector('${bubble}');
    return message?.textContent === ${JSON.stringify(prompt)} && message.getBoundingClientRect().width > 0;
  })()`);
  await page.evaluate('document.fonts.ready');
  await page.send('DOM.enable', {});
  await page.send('CSS.enable', {});
  const { root } = await page.send('DOM.getDocument', {}) as { root: { nodeId: number } };
  const { nodeId } = await page.send('DOM.querySelector', { nodeId: root.nodeId, selector: bubble }) as { nodeId: number };
  const { fonts } = await page.send('CSS.getPlatformFontsForNode', { nodeId }) as { fonts: unknown[] };
  expect(fonts).toContainEqual(expect.objectContaining({ familyName: 'Noto Sans Symbols 2', isCustomFont: true, glyphCount: 2 }));
  expect(fonts).toContainEqual(expect.objectContaining({ familyName: 'Inter', isCustomFont: true }));
});

test('connecting another machine keeps thread rows at their single-machine height', async () => {
  await page.waitFor(`document.querySelectorAll('${id('thread-pr')}').length === 2`);
  const height = () => page.evaluate<number>(`document.querySelector('[data-thread-id="t-descriptors"]').getBoundingClientRect().height`);
  await page.evaluate(`window.__machines = globalThis.__boiteTest.workspace.machines; globalThis.__boiteTest.workspace.machines = window.__machines.slice(0, 1)`);
  let single: number;
  try {
    await page.waitFor(`document.querySelectorAll('${id('thread-row')}').length === 4`);
    single = await height();
  } finally {
    await page.evaluate(`globalThis.__boiteTest.workspace.machines = window.__machines`);
  }
  await page.waitFor(`document.querySelectorAll('${id('thread-row')}').length === 8`);
  await capture('readability-thread-density');
  expect(await height()).toBeCloseTo(single, 1);
  // In Projects the header names the machine; a row repeating it would only take room from the title.
  expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('thread-row')}')).every(e => !e.querySelector('.machine'))`)).toBe(true);
  // The icon stays compact. Both machines have projects of the same names, so their labels follow the titles.
  expect(await page.evaluate(`(() => {
    const rows = Array.from(document.querySelectorAll('${id('project-row')}'));
    // The project's name carries its path and machine in its tooltip (Sidebar).
    const builder = rows.filter(e => e.querySelector('.name').title.endsWith(' · Builder'));
    return builder.length > 0 && builder.length < rows.length && rows.every(e => {
      const host = e.querySelector('${id('project-host')}[title]');
      const label = e.querySelector('${id('project-host-name')}');
      return !!host && host.textContent.trim() === '' && !!label && label.textContent === host.getAttribute('aria-label')
        && label.getBoundingClientRect().left >= e.querySelector('.name').getBoundingClientRect().right
        && (builder.includes(e) ? label.textContent === 'Builder' : label.textContent !== 'Builder');
    });
  })()`)).toBe(true);
  // The tile leads its header, the machine after it. The fold chevron stays visible alongside both.
  expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('project-row')}')).filter(e => e.querySelector('${id('project-host')}')).every(e => !!(e.querySelector('${id('project-tile')}').compareDocumentPosition(e.querySelector('${id('project-host')}')) & Node.DOCUMENT_POSITION_FOLLOWING))`)).toBe(true);
  const visible = `(() => {
    const row = document.querySelector('${id('project-row')}');
    const tile = row.querySelector('${id('project-tile')}'), caret = row.querySelector('.fold-caret');
    return getComputedStyle(tile).opacity === '1' && getComputedStyle(caret).opacity === '1'
      && tile.getBoundingClientRect().right <= caret.getBoundingClientRect().left;
  })()`;
  expect(await page.evaluate<boolean>(visible)).toBe(true);
  // A key first, so the focus that follows reads as the keyboard's.
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Shift', code: 'ShiftLeft', windowsVirtualKeyCode: 16 });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Shift', code: 'ShiftLeft', windowsVirtualKeyCode: 16 });
  await page.evaluate(`document.querySelector('${id('project-row')}').focus()`);
  await page.settleAnimations();
  expect(await page.evaluate<boolean>(visible)).toBe(true);
  await page.evaluate(`document.querySelector('${id('project-row')}').blur()`);
  await showThreadView(page, 'recent');
  // Recent's card says where a row lives once, on the line under its title: another machine as a named icon,
  // then the project in words. No tile leads the title.
  await page.waitFor(`Array.from(document.querySelectorAll('${id('thread-row')}')).every(e => {
    const card = e.closest('.thread'), machines = Array.from(card.querySelectorAll('.machine'));
    return !card.querySelector('${id('project-tile')}') && !!card.querySelector('${id('thread-where')} ${id('thread-project')}')?.textContent.trim()
      && machines.length === (e.dataset.machineId === 'local' ? 0 : 1) && machines.every(m => m.textContent.trim() === '' && m.getAttribute('aria-label') === 'Builder');
  })`);
  await openProjectFilter(page);
  await page.evaluate(`Array.from(document.querySelectorAll('${id('project-filter-menu')} [data-value]')).find(e => { if (e.dataset.value === 'all') return false; const [machine, project] = JSON.parse(e.dataset.value); return JSON.stringify(machine).includes('Builder') && project === 'p-notes'; }).click()`);
  await page.waitFor(`document.querySelectorAll('${id('thread-row')}').length === 1`);
  await closeDisplayOptions(page);
  expect(await height()).toBeCloseTo(single, 1);
  await capture('readability-thread-filtered');
  await openProjectFilter(page);
  await page.click(`${id('project-filter-menu')} [data-value=all]`);
  await closeDisplayOptions(page);
  await showThreadView(page, 'projects');
  await page.evaluate(`globalThis.__boiteTest.workspace.active.setSidebarWidth(208)`);
  await page.waitFor(`document.querySelector('${id('sidebar')}').getBoundingClientRect().width <= 210`);
  await capture('readability-thread-narrow');
  expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('thread-row')} .headline')).every(e => e.scrollWidth <= e.clientWidth)`)).toBe(true);
  // Both names must fit the sticky header even in browsers without text-box trimming.
  await update(`workspace.machines[1].label = 'Remote build machine in the studio';`);
  try {
    expect(await page.evaluate(`(() => {
      const row = document.querySelector('${id('project-row')} .name[title$="Remote build machine in the studio"]').closest('${id('project-row')}');
      const host = row.querySelector('${id('project-host-name')}');
      const names = host.parentElement;
      for (const label of names.children) label.style.textBox = 'normal';
      const box = names.getBoundingClientRect(), head = row.getBoundingClientRect();
      for (const label of names.children) label.style.removeProperty('text-box');
      return {
        truncated: host.clientWidth > 0 && host.scrollWidth > host.clientWidth && getComputedStyle(host).textOverflow === 'ellipsis',
        inside: box.top >= head.top && box.bottom <= head.bottom,
      };
    })()`)).toEqual({ truncated: true, inside: true });
  } finally {
    await update(`workspace.machines[1].label = 'Builder';`);
  }
  await page.evaluate(`globalThis.__boiteTest.workspace.active.setSidebarWidth(280)`);
  await page.send('Emulation.setDeviceMetricsOverride', { width:390, height:844, deviceScaleFactor:1, mobile:true });
  await mobileAction(page, 'mobile-conversations');
  await page.waitFor(`document.querySelector('${id('mobile-list')} .thread')`);
  await capture('readability-thread-phone');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.click(`${id('mobile-list')} .thread`);
  await page.send('Emulation.setDeviceMetricsOverride', { width:1300, height:850, deviceScaleFactor:1, mobile:false });
  await page.click('[data-thread-id="t-trace"]');
}, 30_000);

test('thread metadata, message identity and expandable trace fit a narrow panel', async () => {
  await page.waitFor(`document.querySelectorAll('${id('thread-pr')}').length === 2`);
  expect(await page.evaluate(`document.querySelector('${id('usage-pill')}') === null`)).toBe(true);
  expect(await page.evaluate(`Array.from(document.querySelectorAll('.metadata')).every(e => !e.textContent.includes('No PR') && !e.textContent.includes('My computer') && !e.textContent.includes('Builder'))`)).toBe(true);
  // A row's pull request is an underlined link on the line under its title, beside the row's button and never inside it,
  // named for screen readers and written as its number. Its machine is named once by the project's card, never by the row.
  expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('thread-pr')}')).every(e => !e.closest('.thread').querySelector('.machine, .machine-place') && e.matches('a[href]') && !e.closest('button') && !!e.closest('.thread ${id('thread-where')}') && !!e.getAttribute('aria-label') && /^#\\d+$/.test(e.textContent.trim()) && getComputedStyle(e).textDecorationLine.includes('underline'))`)).toBe(true);
  await page.evaluate(`window.__openedPr = null; window.open = (url) => { window.__openedPr = url; return null; }`);
  const prNumber = (await page.text(id('thread-pr'))).trim().slice(1);
  await page.click(id('thread-pr'));
  await page.waitFor('window.__openedPr !== null');
  expect(await page.evaluate<string>(`window.__openedPr`)).toEndWith(`/pull/${prNumber}`);
  await page.click(id('panel-toggle'));
  await page.waitFor(`document.querySelector('${id('launch-trace')}') || document.querySelector('${id('trace-panel')}')`);
  await page.evaluate(`document.querySelector('${id('launch-trace')}')?.click()`);
  await page.waitFor(`document.querySelectorAll('${id('trace-row')}').length === 3`);
  await page.click(`${id('trace-row')}[data-pid="21140"] summary`);
  await capture('readability-desktop');
  expect(await page.evaluate(`document.querySelector('${id('trace-row')}[data-pid="21140"]').open`)).toBe(true);
  expect(await page.evaluate(`document.querySelector('${id('trace-panel')}').scrollWidth <= document.querySelector('${id('trace-panel')}').clientWidth`)).toBe(true);
  expect(await page.evaluate(`document.querySelector('${id('turn-summary')}').getAttribute('aria-label')`)).toBe('Done');
  await page.send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  await capture('readability-trace-phone');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride',{width:1300,height:850,deviceScaleFactor:1,mobile:false});
  // An open panel is closed from its own head; the header's door stands for opening one.
  await page.click(id('panel-close'));
  await page.waitFor(`!document.querySelector('${id('right-panel')}')`);
}, 30_000);

test('live paragraphs stay visible and preserve completed nodes; reasoning steps keep their place and duration', async () => {
  await update(`const turn = thread.turns[0]; turn.status = 'running'; turn.usage = null; turn.finishedAt = null; turn.startedAt = Date.now(); thread.status = 'running'; thread.memoryEvents = []; const m = thread.messages.at(-1); m.state = 'streaming'; m.parts = [{type:'thinking',text:'**Inspecting files**',startedAt:Date.now()-7000,finishedAt:Date.now()-3000}, {type:'text',text:'First complete paragraph.\\n\\nAn unfinished'}];`);
  await page.waitFor(`document.querySelector('${id('paragraph')}')?.textContent.includes('First complete paragraph.')`);
  expect(await page.text(id('paragraph-pending'))).toBe('An unfinished');
  await page.evaluate(`void (window.__firstParagraph = document.querySelector('${id('paragraph')}'))`);
  await update(`thread.messages.at(-1).parts[1].text += ' paragraph.\\n\\n'; thread.messages.at(-1).parts.push({type:'thinking',text:'**Checking results**',startedAt:Date.now()-2000,finishedAt:null});`);
  await page.waitFor(`document.querySelectorAll('${id('paragraph')}').length === 2`);
  expect(await page.evaluate(`document.querySelector('${id('paragraph')}') === window.__firstParagraph`)).toBe(true);
  // Thoughts alone before a sentence wait behind the line; under it stand what the agent thinks and that it goes on.
  expect(await page.evaluate(`[...document.querySelectorAll('${id('thinking-label')}')].map(label => label.textContent)`)).toEqual(['Checking results', 'Thinking']);
  await openSteps(page);
  await page.waitFor(`!document.querySelector('${id('live-work')}') && document.querySelectorAll('${id('thinking-part')}').length === 2`);
  // A step reads as what it was about: its heading, not the bare word.
  expect(await page.text(id('thinking-label'))).toBe('Inspecting files');
  expect(await page.text(id('thinking-elapsed'))).toBe('4s');
  await page.click(`[data-kind='thinking']:last-child ${id('thinking-toggle')}`);
  await page.waitFor(`document.querySelector('${id('thinking-text')}')?.textContent.includes('Checking results')`);
  await page.click(`[data-kind='thinking']:last-child ${id('thinking-toggle')}`);
  await capture('readability-working');
  await page.send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  await capture('thinking-phone');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride',{width:1300,height:850,deviceScaleFactor:1,mobile:false});
  await update(`thread.messages.at(-1).parts.push({type:'text',text:'Last partial paragraph'});`);
  await page.waitFor(`document.querySelector('${id('turn-summary')}').dataset.status === 'running'`);
  expect(await page.text(id('paragraph-pending'))).toBe('Last partial paragraph');
  await update(`thread.turns[0].status = 'stopped'; thread.turns[0].finishedAt = Date.now(); thread.messages.at(-1).state = 'complete'; thread.status = 'idle';`);
  await page.waitFor(`!document.querySelector('${id('paragraph-pending')}') && document.querySelectorAll('${id('paragraph')}').length === 3`);
  expect(await page.evaluate(`document.querySelectorAll('${id('paragraph')}')[2].textContent`)).toBe('Last partial paragraph');
  expect(await page.evaluate(`document.querySelector('${id('turn-summary')}').getAttribute('aria-label')`)).toBe('Stopped');
  await page.click(id('turn-steps'));
  await page.waitFor(`document.querySelector('${id('turn-steps')}').getAttribute('aria-expanded') === 'false'`);
});

test('goal prompts and markers stay readable and recognized commands are accented while typing', async () => {
  await update(`thread.messages[0].parts = [{type:'text',text:'Internal instructions for the agent',displayText:'/goal Verify two tasks'}]; thread.messages.at(-1).parts = [{type:'text',text:'Two tasks verified.\\n\\n[BOITE_GOAL_COMPLETE]'}]; thread.turns[0].status = 'done';`);
  await page.waitFor(`document.querySelector('.user-text .command')?.textContent === '/goal'`);
  // A conversation is read and written in one size: the answer, the sent prompt and the composer.
  const reading = () => page.evaluate<string[]>(`['.prose', '.user-text', '${id('composer-input')}'].map(selector => { const style = getComputedStyle(document.querySelector(selector)); return style.fontSize + '/' + style.lineHeight; })`);
  // The reading size of the redesign (`--text-reading`, `--leading-reading` in app.css): 16 px on 1.65.
  expect(await reading()).toEqual(['16px/26.4px', '16px/26.4px', '16px/26.4px']);
  expect(await page.evaluate(`document.querySelector('${id('timeline')}').textContent.includes('Internal instructions')`)).toBe(false);
  expect(await page.evaluate(`document.querySelector('${id('timeline')}').textContent.includes('[BOITE_GOAL_COMPLETE]')`)).toBe(false);
  for (const command of ['/goal', '/loop', '/model', '/effort']) {
    await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.value = '${command} sample'; input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
    await page.waitFor(`document.querySelector('${id('command-highlight')}')?.textContent === '${command}'`);
  }
  await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.value = '/unknown sample'; input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
  await page.waitFor(`!document.querySelector('${id('command-highlight')}')`);
  await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.value = '/goal Verify another task'; input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
  await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.value = '/goal ' + 'Check a long prompt that wraps over several lines. '.repeat(40); input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
  await page.waitFor(`document.querySelector('${id('composer-input')}').scrollHeight > document.querySelector('${id('composer-input')}').clientHeight`);
  await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.scrollTop = input.scrollHeight; input.dispatchEvent(new Event('scroll')); })()`);
  await page.waitFor(`document.querySelector('.input-mirror').style.transform === 'translateY(-' + document.querySelector('${id('composer-input')}').scrollTop + 'px)'`);
  // ResizeObserver updates the mirrored width after the textarea gains its scrollbar.
  await page.waitFor(`Math.abs(document.querySelector('.input-mirror').getBoundingClientRect().width - document.querySelector('${id('composer-input')}').clientWidth) < 1`);
  await capture('readability-composer-long');
  await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.value = '/goal Verify another task'; input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
  await capture('readability-goal');
  await page.send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  await capture('readability-chat-phone');
  await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.value = '/goal ' + 'Check a long prompt that wraps over several lines. '.repeat(8); input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
  await page.waitFor(`Math.abs(document.querySelector('.input-mirror').getBoundingClientRect().width - document.querySelector('${id('composer-input')}').clientWidth) < 1`);
  const phoneText = await page.evaluate<{ inputFont: string[]; mirrorFont: string[]; inputHeight: number; mirrorHeight: number }>(`(() => {
    const input = document.querySelector('${id('composer-input')}');
    const mirror = document.querySelector('.input-mirror');
    const typography = element => {
      const style = getComputedStyle(element);
      return [style.fontFamily, style.fontSize, style.fontWeight, style.fontStyle, style.lineHeight, style.letterSpacing];
    };
    return { inputFont: typography(input), mirrorFont: typography(mirror), inputHeight: input.scrollHeight, mirrorHeight: mirror.scrollHeight };
  })()`);
  expect(phoneText.mirrorFont).toEqual(phoneText.inputFont);
  // A phone reads at the same size as a desktop.
  expect(await reading()).toEqual(['16px/26.4px', '16px/26.4px', '16px/26.4px']);
  expect(Math.abs(phoneText.mirrorHeight - phoneText.inputHeight)).toBeLessThan(2);
  await capture('readability-composer-phone');
  await page.evaluate(`document.documentElement.dataset.theme = 'light'`);
  await capture('readability-chat-light');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
});

test('tool activity folds unsuccessful calls and keeps their details accessible at desktop and phone widths', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width:1300, height:850, deviceScaleFactor:1, mobile:false });
  await page.evaluate(`(() => { const input = document.querySelector('${id('composer-input')}'); input.value = ''; input.dispatchEvent(new Event('input',{bubbles:true})); })()`);
  await update(`
    const turn = thread.turns[0]; turn.status = 'running'; turn.usage = null; turn.finishedAt = null; turn.startedAt = Date.now() - 120000;
    thread.status = 'running'; thread.memoryEvents = [];
    thread.messages[0].parts = [{type:'text',text:'Keep the archive branch and publish the project.'}];
    const m = thread.messages.at(-1); m.state = 'streaming';
    m.parts = [
      { type:'thinking', text:'**Inspecting project files**\\nCheck the repository before publishing.' },
      { type:'text', text:'I will keep the archived version on its branch, then publish both branches.\\n\\n' },
      { type:'tool', toolId:'readability-check', name:'exec_command', input:{cmd:'git status --short\\ngit branch -vv\\ngit remote -v'}, output:'warning: progress on stderr\\nerror: quoted documentation', status:'done', exitCode:0 },
      { type:'question', questionId:'readability-question', text:'Which remote should receive the branches?', options:[{id:'private',label:'Private repository'}], allowText:true, multiple:false, async:true, answer:{optionIds:['private'],text:'Create it on GitHub.'} },
      { type:'tool', toolId:'readability-read', name:'Read', input:{file_path:'README.md'}, output:'Project documentation', status:'done' },
      { type:'thinking', text:'' },
      { type:'tool', toolId:'readability-failed', name:'Bash', input:{command:'git remote get-url origin'}, output:'Earlier successful output\\nerror: No such remote origin', status:'error', exitCode:128 },
      { type:'tool', toolId:'readability-failed-test', name:'Bash', input:{command:'bun test tests/e2e/example.test.ts'}, output:'bun test v1.4.2\\n(pass) first case\\n(fail) reload keeps messages\\n 1 pass\\n 1 fail', status:'error', exitCode:1 },
      { type:'tool', toolId:'readability-failed-rebase', name:'Bash', input:{command:'git rebase origin/main'}, output:'Rebasing (1/1)\\rAuto-merging docs/example.md\\nCONFLICT (content): Merge conflict in docs/example.md', status:'error', exitCode:1 },
      { type:'tool', toolId:'readability-hidden-error', name:'Bash', input:{command:'git status 2>/dev/null'}, output:'Earlier successful output', status:'error', exitCode:128 },
      { type:'tool', toolId:'readability-search', name:'Grep', input:{pattern:'repository'}, output:'README.md:3', status:'done' },
      { type:'text', text:'I will create the private repository and publish the branches.\\n\\n' },
      { type:'tool', toolId:'readability-live', name:'Bash', input:{command:'gh repo create sample-project --private --source=. --remote=origin'}, output:null, status:'running', startedAt:Date.now()-2000 }
    ];
  `);
  await page.waitFor(`document.querySelector('${id('question-card')}[data-state=answered]')`);
  await page.evaluate(`document.documentElement.dataset.theme = 'dark'`);
  await capture('activity-desktop-folded');
  // Each run of steps is one line between what it said and asked; under the last sentence, the call it is at.
  const run = `${id('tool-group')}[data-count="6"]`;
  expect(await page.evaluate(`[...document.querySelectorAll('${id('tool-group')}')].map(group => group.dataset.count)`)).toEqual(['1', '6']);
  expect(await page.text(id('tool-group-label'))).toBe('Ran 1 command');
  expect(await page.evaluate(`[...document.querySelectorAll('${id('tool-card')} .line')].map(line => line.textContent)`)).toEqual(['Running gh repo create']);
  expect(await page.text(id('tool-group-issues'))).toBe('4');
  expect(await page.evaluate(`document.querySelector('${run} ${id('tool-group-toggle')}').getAttribute('aria-label')`)).toContain('4 unsuccessful calls');
  expect(await page.evaluate(`document.querySelectorAll('${id('tool-error-preview')}').length`)).toBe(0);
  expect(await page.evaluate(`document.querySelector('${id('question-toggle')}').getAttribute('aria-expanded')`)).toBe('false');
  expect(await page.evaluate(`document.querySelector('${id('tool-card')}[data-status=running] .line').textContent`)).toBe('Running gh repo create');
  expect(await page.text(id('turn-elapsed'))).toMatch(/^Working for 2m/);
  for (const width of [1300,390]) {
    await page.send('Emulation.setDeviceMetricsOverride', {width,height:850,deviceScaleFactor:1,mobile:width<720});
    await page.click(id('question-toggle'));
    await page.waitFor(`document.querySelector('${id('question-toggle')}').getAttribute('aria-expanded') === 'true'`);
    expect(await page.text(id('question-text'))).toBe('Which remote should receive the branches?');
    await page.evaluate(`document.querySelector('${id('question-toggle')}').scrollIntoView({block:'center'})`);
    await capture(width<720 ? 'activity-phone-expanded' : 'activity-desktop-expanded');
    await page.click(id('question-toggle'));
    await page.waitFor(`document.querySelector('${id('question-toggle')}').getAttribute('aria-expanded') === 'false'`);
    await page.evaluate(`document.querySelector('${id('timeline')}').scrollTop = 0`);
    await capture(width<720 ? 'activity-phone' : 'activity-desktop');
    await page.click(`${run} ${id('tool-group-toggle')}`);
    await page.waitFor(`document.querySelectorAll('${id('tool-card')}[data-status=error]').length === 4`);
    expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('tool-exit-code')}')).map(e => e.textContent)`)).toEqual(['Exit code 128', 'Exit code 1', 'Exit code 1', 'Exit code 128']);
    expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('tool-card')}[data-status=error]')).every(e => { const preview = e.querySelector('${id('tool-error-preview')}'); return preview === null || preview.closest('[inert]') !== null; })`)).toBe(true);
    await page.click(`${id('tool-card')}[data-status=error] ${id('tool-toggle')}`);
    await page.waitFor(`document.querySelector('${id('tool-error-preview')}')?.textContent === 'error: No such remote origin'`);
    expect(await page.text(`${id('tool-card')}[data-status=error] ${id('tool-output')}`)).toBe('Earlier successful output\nerror: No such remote origin');
    await page.evaluate(`document.querySelector('${id('tool-card')}[data-status=error]').scrollIntoView({block:'center'})`);
    await capture(width<720 ? 'activity-phone-errors' : 'activity-desktop-errors');
    await page.click(`${id('tool-card')}[data-status=error] ${id('tool-toggle')}`);
    await page.click(`${run} ${id('tool-group-toggle')}`);
    await page.waitFor(`document.querySelector('${run} ${id('tool-group-toggle')}').getAttribute('aria-expanded') === 'false'`);
    expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
    const rows = await page.evaluate<number[]>(`Array.from(document.querySelectorAll('${id('question-toggle')}, ${id('tool-toggle')}, ${id('thinking-toggle')}')).filter(e=>!e.closest('[inert]')).map(e=>e.getBoundingClientRect().height)`);
    expect(rows.every(height => height >= (width<720 ? 44 : 30))).toBe(true);
  }
  await update(`thread.messages.at(-1).parts.at(-1).status = 'done';`);
  await page.waitFor(`document.querySelector('${id('turn-summary')}[data-status=running]')`);
}, 30_000);

test('in forced colors a focused text field still shows where the keyboard is', async () => {
  const origin = await page.evaluate<string>('location.origin');
  await page.send('Emulation.clearDeviceMetricsOverride', {});
  await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'forced-colors', value: 'active' }] });
  try {
    await page.navigate(`${origin}/?fake=1&open=recent`);
    await page.waitFor(`document.querySelector('${id('composer-input')}') && document.querySelector('${id('sidebar-search-open')}')`);
    // A key first, so the focus that follows reads as the keyboard's.
    const ring = async (name: string) => {
      await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Shift', code: 'ShiftLeft', windowsVirtualKeyCode: 16 });
      await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Shift', code: 'ShiftLeft', windowsVirtualKeyCode: 16 });
      return page.evaluate<string>(`(() => {
        const element = document.querySelector('${id(name)}');
        element.focus();
        const style = getComputedStyle(element);
        return element.matches(':focus-visible') ? style.outlineStyle + ' ' + style.outlineWidth : 'not focus-visible';
      })()`);
    };
    const composer = await ring('composer-input');
    await page.click(id('sidebar-search-open'));
    await page.waitFor(`document.querySelector('${id('palette-input')}')`);
    const search = await ring('palette-input');
    await capture('readability-forced-focus');
    expect(composer).toMatch(/^solid [1-9]/);
    expect(search).toMatch(/^solid [1-9]/);
  } finally {
    await page.send('Emulation.setEmulatedMedia', { features: [] });
  }
}, 30_000);

test('PR links appear during work without remounting and disappear after a move to a plain folder', async () => {
  const origin = await page.evaluate<string>('location.origin');
  await page.send('Emulation.setDeviceMetricsOverride', { width:1300, height:850, deviceScaleFactor:1, mobile:false });
  await page.navigate(`${origin}/?fake=1&open=recent`);
  await page.waitFor(`document.querySelectorAll('${id('thread-row')}').length === 4`);
  await page.click('[data-thread-id="t-trace"]');
  await page.waitFor(`document.querySelector('.thread:has([data-thread-id="t-trace"]) ${id('thread-pr')}')`);
  await update(`
    for (const title of ['First shared-folder conversation', 'Second shared-folder conversation']) {
      await store.client.call('threads.create', { projectId: thread.projectId, providerId: thread.providerId, accountId: thread.accountId, model: thread.model, title });
    }
  `);
  // Quiet conversations below the card's last live row fold under its "Show N more" (lib/card-fold.ts): unfolded,
  // the two new ones are rows of their own.
  const more = `${id('sidebar')} section${id('project')}[data-project-id="p-boite"] ${id('project-more')}`;
  if (await page.evaluate<boolean>(`!!document.querySelector('${more}')`)) await page.click(more);
  await page.waitFor(`Array.from(document.querySelectorAll('${id('thread-row')}')).filter(row => row.textContent.includes('shared-folder conversation')).length === 2`);
  const sharedRowsHaveNoPr = `Array.from(document.querySelectorAll('${id('thread-row')}')).filter(row => row.textContent.includes('shared-folder conversation')).every(row => !row.closest('.thread').querySelector('${id('thread-pr')}'))`;
  // A row's place line shows its pull request at rest, the thread's live branch after it at the line's end.
  const prBeforeBranch = (scope: string) => page.evaluate<boolean>(`(() => {
    const links = Array.from(document.querySelectorAll('${scope} ${id('thread-pr')}'));
    return links.length > 0 && links.every(pr => {
      const branch = pr.nextElementSibling;
      const live = globalThis.__boiteTest.workspace.active.threads.find(thread => thread.id === pr.closest('.thread').querySelector('[data-thread-id]').dataset.threadId)?.branch;
      return pr.getBoundingClientRect().width > 0 && !!branch?.matches('${id('thread-branch')}') && pr.getBoundingClientRect().right < branch.getBoundingClientRect().left
        && !!live && branch.title === live;
    });
  })()`);
  expect(await page.evaluate(sharedRowsHaveNoPr)).toBe(true);
  expect(await prBeforeBranch(id('sidebar'))).toBe(true);
  await capture('pr-links-desktop');
  await showThreadView(page, 'recent');
  // Recent lists the same cards without the project sections: each names its project, and the pull request stays on its line.
  await page.waitFor(`!document.querySelector('${id('sidebar')} section${id('project')}') && document.querySelector('${id('sidebar')} ${id('thread-project')}')`);
  expect(await prBeforeBranch(id('sidebar'))).toBe(true);
  await capture('pr-links-recent');
  // The cards carry the pull request: the live one is followed there.
  await showThreadView(page, 'projects');
  await page.waitFor(`document.querySelector('${id('sidebar')} section${id('project')} ${id('thread-pr')}')`);
  await page.evaluate(`(() => {
    const store = globalThis.__boiteTest.workspace.active, client = store.client;
    window.__prOriginal = client.call.bind(client);
    window.__publishedPr = null;
    window.__prRow = document.querySelector('[data-thread-id="t-trace"]');
    client.call = (method, params) => method === 'threads.pullRequest' && params.threadId === 't-trace'
      ? Promise.resolve(window.__publishedPr) : window.__prOriginal(method, params);
    const summary = store.threads.find(thread => thread.id === 't-trace');
    summary.branch = 'boite/publish-live-pr'; summary.status = 'running';
  })()`);
  const livePr = `.thread:has([data-thread-id="t-trace"]) ${id('thread-pr')}`;
  await page.waitFor(`!document.querySelector('${livePr}') && document.querySelector('[data-thread-id="t-trace"][data-status="running"]')`);
  await page.evaluate(`window.__publishedPr = { number:185, url:'https://github.com/example/repo/pull/185', state:'OPEN' }`);
  await page.waitFor(`document.querySelector('${livePr}')?.textContent.includes('#185')`, 25_000);
  expect(await page.evaluate(`document.querySelector('[data-thread-id="t-trace"]') === window.__prRow`)).toBe(true);
  expect(await page.evaluate(`document.querySelector('[data-thread-id="t-trace"]').dataset.status`)).toBe('running');
  expect(await prBeforeBranch(id('sidebar'))).toBe(true);
  await capture('pr-live-desktop');
  await showThreadView(page, 'projects');
  await page.send('Emulation.setDeviceMetricsOverride', { width:390, height:844, deviceScaleFactor:1, mobile:true });
  await mobileAction(page, 'mobile-conversations');
  // The phone keeps the project expanded after we opened it on desktop; its quiet rows fold on their own (lib/card-fold.ts).
  const phoneMore = `${id('mobile-list')} ${id('project-more')}[aria-expanded="false"]`;
  if (await page.evaluate<boolean>(`!!document.querySelector('${phoneMore}')`)) await page.click(phoneMore);
  await page.waitFor(`Array.from(document.querySelectorAll('${id('mobile-list')} .thread')).filter(row => row.textContent.includes('shared-folder conversation')).length === 2`);
  // A phone's row carries the pull request on its place line (MobileThreadRow.svelte), the live branch after it; a row without one shows none.
  const phoneRow = `${id('mobile-list')} ${id('mobile-thread-t-trace')}`;
  await page.waitFor(`document.querySelector('${phoneRow}')?.title.split('\\n').includes('boite/publish-live-pr')`);
  const phonePrs = `Array.from(document.querySelectorAll('${id('mobile-list')} ${id('thread-pr')}'))`;
  await page.waitFor(`${phonePrs}.length === 1 && ${phonePrs}[0].textContent.includes('#185')`);
  expect(await page.evaluate(`(() => { const pr = ${phonePrs}[0], row = document.querySelector('${phoneRow}'); return [pr.getAttribute('href'), row.contains(pr) || row.parentElement.contains(pr), pr.nextElementSibling?.matches('${id('thread-branch')}') && pr.nextElementSibling.title]; })()`)).toEqual(['https://github.com/example/repo/pull/185', true, 'boite/publish-live-pr']);
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await capture('pr-links-phone');
  await page.send('Emulation.setDeviceMetricsOverride', { width:1300, height:850, deviceScaleFactor:1, mobile:false });
  await page.evaluate(`(() => {
    const store = globalThis.__boiteTest.workspace.active;
    store.client.call = window.__prOriginal;
    const summary = store.threads.find(thread => thread.id === 't-trace');
    summary.status = 'idle';
  })()`);
  await update(`const drafts = await store.client.call('projects.drafts', {}); await store.move('t-trace', drafts.id);`);
  await page.waitFor(`document.querySelector('[data-thread-id="t-trace"]') && !document.querySelector('.thread:has([data-thread-id="t-trace"]) ${id('thread-pr')}')`);
  expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.threads.find(thread => thread.id === 't-trace').branch`)).toBeNull();
  expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.client.call('threads.pullRequest', { threadId: 't-trace' })`)).toBeNull();
}, 45_000);

test('hidden reasoning and protocol text leave no extra gap before tools on desktop and phone', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', {width:1300,height:850,deviceScaleFactor:1,mobile:false});
  await page.navigate(await page.evaluate<string>('location.origin + "/?fake=1&open=recent"'));
  await page.waitFor(`document.querySelector('[data-thread-id="t-trace"]')`);
  await page.click('[data-thread-id="t-trace"]');
  await page.waitFor(`globalThis.__boiteTest.workspace.active.openThread?.id === 't-trace'`);
  await update(`
    thread.status = 'idle'; thread.memoryEvents = [];
    const m = thread.messages.at(-1); m.state = 'complete';
    thread.messages = [thread.messages[0], m];
    m.parts = [
      {type:'thinking',text:'',startedAt:1000,finishedAt:2000},
      {type:'thinking',text:''},
      {type:'text',text:'[BOITE_GOAL_COMPLETE]'},
      {type:'tool',toolId:'gap-search',name:'Grep',input:{pattern:'padding'},output:'src/app.css:12',status:'done'},
      {type:'tool',toolId:'gap-command',name:'Bash',input:{command:'git status --short'},output:'',status:'done'}
    ];
  `);
  await openSteps(page);
  for (const width of [1300, 390]) {
    await page.send('Emulation.setDeviceMetricsOverride', {width,height:850,deviceScaleFactor:1,mobile:width<720});
    await page.waitFor(`getComputedStyle(document.querySelector('${id('thinking-part')}')).visibility === 'visible'`);
    await page.waitFor(`document.querySelector('${id('thinking-elapsed')}')?.textContent === '1s'`);
    await capture(`thinking-gap-${width}`);
    const gap = await page.evaluate<number>(`(() => {
      const thought = document.querySelector('${id('thinking-part')}');
      const tools = document.querySelector('${id('tool-group')}');
      return tools.getBoundingClientRect().top - thought.getBoundingClientRect().bottom;
    })()`);
    expect(gap).toBe(12);
    expect(await page.evaluate(`document.querySelector('${id('thinking-part')}').closest('.parts').children.length`)).toBe(2);
    expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  }
  await page.send('Emulation.setDeviceMetricsOverride', {width:1300,height:850,deviceScaleFactor:1,mobile:false});
}, 30_000);

test('a run of calls reads as the agent\'s own summaries, and a step of reasoning as where it stands', async () => {
  await update(`const turn = thread.turns[0]; turn.status = 'done'; turn.finishedAt = Date.now(); thread.status = 'idle'; const m = thread.messages.at(-1); m.state = 'complete'; const now = Date.now(); m.parts = [
    {type:'tool',toolId:'sum-a',name:'Read',input:{file_path:'rules.md'},output:'A row counts when its number is prime.',status:'done',startedAt:now-9000,finishedAt:now-8600,summary:'Read rules.md and data.txt'},
    {type:'tool',toolId:'sum-b',name:'Read',input:{file_path:'data.txt'},output:'alpha 3\\nbeta 7',status:'done',startedAt:now-8500,finishedAt:now-8100,summary:'Read rules.md and data.txt'},
    {type:'thinking',text:'Testing N=2 gives shifted values 5, 9, 14 and 7, so exactly two are prime and their sum, 12, divides by 4. I will check it with one command before answering.\\n\\n',startedAt:now-8000,finishedAt:now-3700},
    {type:'tool',toolId:'sum-c',name:'Bash',input:{command:'python3 -c "print(2)"'},output:'2',status:'done',startedAt:now-3600,finishedAt:now-3000,summary:'Found N=2 with a prime search'},
    {type:'text',text:'N = 2: only 5 and 7 are prime, and 12 divides by 4.'}];`);
  await openSteps(page);
  const label = `document.querySelector('${id('tool-group-label')}')?.textContent`;
  await page.waitFor(`${label} === 'Read rules.md and data.txt · Found N=2 with a prime search'`);
  await page.click(id('tool-group-toggle'));
  await page.waitFor(`document.querySelector('${id('thinking-label')}')?.textContent === 'Testing N=2 gives shifted values 5, 9, 14 and 7, so exactly two are prime and their sum, 12, divides by 4'`);
  await capture('agent-summaries-desktop');
  await page.send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  await capture('agent-summaries-phone');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride',{width:1300,height:850,deviceScaleFactor:1,mobile:false});
  await page.click(id('tool-group-toggle'));
  // One call of the run without a line yet: the counted sentence, never half a description.
  await update(`delete thread.messages.at(-1).parts[3].summary;`);
  await page.waitFor(`${label} === 'Read 2 files and ran 1 command'`);
});

test('multiple-choice questions are checkboxes and single-choice ones radios, each row leading with its number', async () => {
  await page.evaluate(`document.documentElement.dataset.theme = 'dark'`);
  // A waiting question is written once, at the top of the composer card; the message keeps a quiet line.
  const card = `${id('thread-decision')} ${id('question-card')}`;
  const option = (index: number) => `${card} ${id('question-option')}:nth-child(${index})`;
  for (const multiple of [true, false]) {
    await update(`
      const turn = thread.turns[0];
      turn.status = 'running'; thread.status = 'waiting';
      const request = { id: 'indicator-' + ${multiple}, threadId: thread.id, turnId: turn.id,
        text: 'When should cutscenes play?', options: [{id:'start',label:'Start of a run'},
          {id:'age',label:'Age transition'}, {id:'leader',label:'Arrival of a war chief'}],
        allowText: false, multiple: ${multiple}, createdAt: Date.now() };
      store.pendingQuestions = [request];
      thread.messages.at(-1).parts = [{type:'question', questionId:request.id,
        text:request.text, options:request.options, allowText:false, multiple:request.multiple, answer:null}];
    `);
    await page.waitFor(`document.querySelector('${option(1)}')?.getAttribute('role') === '${multiple ? 'checkbox' : 'radio'}'`);
    for (const [width, height] of [[1300, 850], [390, 844]]) {
      await page.send('Emulation.setDeviceMetricsOverride', {width, height, deviceScaleFactor:1, mobile:width === 390});
      // Docked, every row leads with its key, the composer's 1 to 9, whatever the kind: the role says one choice or several.
      expect(await page.evaluate(`[1, 2, 3].map(index => { const box = document.querySelector('${card} ${id('question-option')}:nth-child(' + index + ') .box'); return box.classList.contains('key') && !box.classList.contains('round') ? box.textContent.trim() : null; })`)).toEqual(['1', '2', '3']);
      await page.click(option(1));
      await page.click(option(2));
      expect(await page.evaluate(`document.querySelector('${option(1)}').getAttribute('aria-checked')`)).toBe(String(multiple));
      expect(await page.evaluate(`document.querySelector('${option(2)}').getAttribute('aria-checked')`)).toBe('true');
      // Docked in the composer, a picked choice turns its number to a check: two picks, or the one a radio keeps.
      expect(await page.evaluate(`document.querySelectorAll('${card} .box svg').length`)).toBe(multiple ? 2 : 1);
      await capture(`question-${multiple ? 'checkboxes' : 'radios'}-${width}`);
      await page.click(option(2));
      expect(await page.evaluate(`document.querySelector('${option(2)} .box svg') === null`)).toBe(true);
      if (multiple) await page.click(option(1));
    }
    // Start the next question expanded on desktop. New questions on a phone start folded.
    await page.send('Emulation.setDeviceMetricsOverride', {width:1300, height:850, deviceScaleFactor:1, mobile:false});
    await page.waitFor('innerWidth === 1300');
  }
}, 30_000);

test('search results scroll without shrinking the excerpts on desktop and phone', async () => {
  await update(`
    thread.messages[0].parts = [{ type: 'text', text: 'Find this passage in the longer thread. '.repeat(16) }];
    store.findOpen = true; store.findRequest += 1;
  `);
  await page.waitFor(`document.querySelector('${id('find-input')}')`);
  await page.type(id('find-input'), 'passage');
  await page.click(id('find-count'));
  await page.waitFor(`document.querySelectorAll('${id('find-result')}').length >= 16`);
  for (const width of [1280, 390]) {
    await page.send('Emulation.setDeviceMetricsOverride', { width, height: 800, deviceScaleFactor: 1, mobile: width < 720 });
    await page.settleAnimations();
    expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('find-result-words')}')).every(node =>
      node.getBoundingClientRect().height + 1 >= parseFloat(getComputedStyle(node).lineHeight))`)).toBe(true);
  }
  await page.click(id('find-close'));
}, 30_000);
