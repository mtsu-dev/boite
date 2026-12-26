import { js } from '../../tests/e2e/lib/js.ts';
import { HISTORY, MOCHI, PICTURES } from './fixture.ts';

/** `@name` stands for `[data-testid="name"]`. */
export const css = (selector: string) => selector.replace(/@([\w-]+)/g, '[data-testid="$1"]');
const query = (selector: string) => `document.querySelector(${js(css(selector))})`;

/** One gesture and what answers it. */
export interface Step {
  name: string;
  /** What is pressed, right-clicked or dragged. */
  press?: string;
  context?: string;
  /** A second press, sent before the first was answered. */
  andPress?: string;
  /** On what `press` names: a drag of so many pixels to the right, or a wheel turned by so many a notch. */
  drag?: number;
  wheel?: number;
  /** Chords, sent one after the other with no wait: `Control+k`, `Alt+ArrowDown`, `a`. */
  keys?: string[];
  /** Run in the page, for what has no element: the system's Back. */
  run?: string;
  /** The element that answers, as an expression: null until it is there. */
  ready: string;
  /** Text of what is in view, read each frame: the pictures a person sees on the way. */
  picture?: string;
  /** Puts the page back for the next step: waited for, not in the table. */
  setup?: boolean;
}

export interface Walk {
  params: string;
  phone?: boolean;
  steps: Step[];
}

const store = '__bench.store';
const chat = query('@chat');
const page = (id: string) => `[data-testid="thread-row"][data-thread-id="${id}"]`;
/** Gone, or on its way out: a leave's animation is the answer, not a wait for one. */
const gone = (selector: string, stays: string) => `!${query(`${selector}:not(.closing)`)} && ${query(stays)}`;
/** The conversation is the open one, its title says so and one of its own messages is drawn. */
const opened = (id: string, root = chat) =>
  `${store}.openThread?.id === ${js(id)} && ${store}.openThread.messages.some(m => ${root}?.querySelector('[data-mid="' + m.id + '"]')) ? ${root} : null`;
/** Title in view, first and last message in view. */
const timeline = `(() => { const rows = [...document.querySelectorAll('[data-testid=timeline] [data-mid]')];
  return [document.querySelector('[data-testid=thread-title]')?.textContent.trim(), rows.length && rows[0].dataset.mid + '..' + rows.at(-1).dataset.mid + ' (' + rows.length + ')'].join(' | '); })()`;

const open = (name: string, id: string): Step => ({ name, press: page(id), ready: opened(id), picture: timeline });
const key = (name: string, chord: string, ready: string, setup = false): Step => ({ name, keys: [chord], ready, setup });
const shut = (selector: string, stays = '@chat'): Step => key(`close ${selector}`, 'Escape', gone(selector, stays), true);
/** A menu opened twice: its first time, then with its code there. */
const menu = (name: string, trigger: string, popup: string, how: 'press' | 'context' = 'press'): Step[] => [
  { name: `${name}, first time`, [how]: trigger, ready: query(popup) }, shut(popup),
  { name: `${name}, again`, [how]: trigger, ready: query(popup) }, shut(popup),
];

const SETTINGS = ['general', 'appearance', 'keyboard', 'voice', 'accounts', 'plugins', 'mcp', 'brain', 'limits', 'usage', 'browser',
  'machines', 'resources', 'task-manager', 'experiments', 'diagnostics', 'advanced'];
const settingsPage = (id: string) => `${query(`@settings-tab-${id}[aria-current=page]`)} && ${query('@settings section.framed')}`;
const PANELS: Record<string, string> = {
  changes: '@changes-panel', files: '@files-row, @files-empty', tasks: '@tasks-panel', trace: '@trace-table, @trace-empty',
  agents: '@delegation-surface', messages: '@agent-messages-surface', 'agent-browser': '@agent-browser-surface', device: '@device-surface',
};
const panel = (kind: string) => `${query(`@panel-tab[data-kind="${kind}"][aria-selected=true]`)} && ${query(PANELS[kind]!.split(', ').map(one => `@right-panel ${one}`).join(', '))} ? ${query('@right-panel')} : null`;

const list = query('.mobile-list');
const listed = `!${query('@mobile-back')} && !${query('.mobile-list.covered')} && ${list}`;
const tab = (id: string, ready: string) => ({ name: `tab ${id}`, press: `@mobile-${id}`, ready: `${query(`@mobile-${id}[aria-current=page]`)} && ${ready}` });
const phoneOpen = (name: string, id: string): Step => ({ name, press: `@mobile-thread-${id}`, ready: opened(id), picture: timeline });
const phoneBack = (name: string): Step => ({ name, press: '@mobile-back', ready: listed });

export const walks: Record<string, Walk> = {
  threads: { params: 'latency=1000&mochi=1&heavy=1&council=1', steps: [
    open('conversation, never seen', 't-trace'),
    open('very long conversation, never seen', HISTORY),
    open('conversation, seen', 't-trace'),
    open('very long conversation, seen', HISTORY),
    open('conversation of another project, never seen', 't-descriptors'),
    open('conversation at work, never seen', 't-scheduler'),
    open('heavy conversation, never seen', 't-heavy'),
    open('heavy conversation left for a seen one', 't-trace'),
    { name: 'mochi conversation, never seen', press: `@sidebar-mochi[aria-label^="${MOCHI}"]`,
      ready: `${query(`@sidebar-mochi[aria-label^="${MOCHI}"][aria-current=page]`)} && ${query('@timeline [data-mid]')} ? ${chat} : null`, picture: timeline },
    open('conversation from a mochi', 't-trace'),
    { name: 'back', press: '@history-back', ready: `${store}.page === 'agents' && ${query('@timeline [data-mid]')} && ${chat}` },
    { name: 'forward', press: '@history-forward', ready: opened('t-trace') },
    { name: 'next conversation, key', keys: ['Alt+ArrowDown'], ready: `${store}.openThread?.id !== 't-trace' && ${query('@timeline [data-mid]')} && ${chat}`, picture: timeline },
    { name: 'previous conversation, key', keys: ['Alt+ArrowUp'], ready: opened('t-trace'), picture: timeline },
    { name: 'new conversation, button', press: '@new-thread', ready: `!${store}.openThread && ${query('@composer-input')} && ${chat}` },
    open('conversation from a draft', 't-trace'),
    { name: 'new conversation, key', keys: ['Control+n'], ready: `!${store}.openThread && document.activeElement === ${query('@composer-input')} && ${chat}` },
  ] },
  list: { params: 'latency=100&working=6&activity=1&mochi=1', steps: [
    { name: 'fold the sidebar', press: '@sidebar-toggle', ready: chat },
    { name: 'unfold the sidebar', press: '@sidebar-toggle', ready: query('@sidebar') },
    { name: 'activity, first time', press: '@nav-activity', ready: query('@activity-list') },
    { name: 'back to the conversations', press: '@nav-activity', ready: `!${query('@activity-list')} && ${query('@thread-row')} && ${chat}` },
    { name: 'activity, again', press: '@nav-activity', ready: query('@activity-list') },
    { name: 'back to the conversations', press: '@nav-activity', ready: `!${query('@activity-list')} && ${query('@thread-row')} && ${chat}`, setup: true },
    { name: 'fold a project', press: '@project-row', ready: `${query('@project-row[aria-expanded=false]')} && ${query('@sidebar')}` },
    { name: 'unfold a project', press: '@project-row[aria-expanded=false]', ready: `!${query('@project-row[aria-expanded=false]')} && ${query('@sidebar')}` },
    { name: 'show the archived ones', press: '@project-archived-toggle', ready: query('@project-archived:not([hidden])') },
    ...menu('display menu', '@grouping-options', '@grouping-options-menu'),
    ...menu('conversation menu, right click', page(HISTORY), '@context-menu', 'context'),
    ...menu('project menu', '@project-menu', '@context-menu'),
  ] },
  search: { params: 'latency=1000', steps: [
    key('palette, first time', 'Control+k', query('@palette')),
    { name: 'first letter', keys: ['r'], ready: `${query('@palette-input')}.value === 'r' && ${query('@palette')}` },
    { name: 'second letter', keys: ['e'], ready: `${query('@palette-input')}.value === 're' && ${query('@palette')}` },
    key('leave the palette', 'Escape', gone('@palette', '@chat')),
    key('palette, again', 'Control+k', query('@palette')), shut('@palette'),
    { name: 'palette, button', press: '@sidebar-search-open', ready: query('@palette') }, shut('@palette'),
    open('long conversation', HISTORY),
    key('find in the conversation', 'Control+f', query('@find-bar')),
    { name: 'find, first letter', keys: ['t'], ready: `${query('@find-input')}.value === 't' && ${query('@find-bar')}` },
    shut('@find-bar'),
  ] },
  menus: { params: 'latency=100&working=3', steps: [
    open('the conversation', 't-trace'),
    ...menu('model picker', '@composer-picker', '@composer-picker-menu'),
    ...menu('effort', '@composer-effort', '@composer-effort-menu'),
    ...menu('permission mode', '@composer-mode', '@composer-mode-menu'),
    ...menu('conversation menu', '@thread-menu-trigger', '@thread-menu-trigger-menu'),
    key('the message box', 'Control+l', `document.activeElement === ${query('@composer-input')} && ${chat}`, true),
    { name: 'commands', keys: ['/'], ready: query('@slash-menu') },
    { name: 'empty the field', keys: ['Escape', 'Backspace'], ready: `!${query('@slash-menu')} && ${chat}`, setup: true },
    { name: 'files', keys: ['@'], ready: query('@mention-menu') },
    { name: 'empty the field', keys: ['Escape', 'Backspace'], ready: `!${query('@mention-menu')} && ${chat}`, setup: true },
    ...menu('limits', '@nav-limits', '@limits-glance'),
    ...menu('work', '@foot-work', '@foot-work-panel'),
  ] },
  settings: { params: 'latency=1000', steps: [
    { name: 'settings, first time', press: '@nav-settings', ready: `${query('@settings-home-page')} && ${query('@settings')}` },
    ...SETTINGS.map(id => ({ name: `settings, ${id}`, press: `@settings-tab-${id}`, ready: settingsPage(id) })),
    { name: 'leave settings', press: '@settings-back', ready: `!${query('@settings')} && ${query('@timeline [data-mid]')} && ${chat}` },
    { name: 'settings, again', press: '@nav-settings', ready: query('@settings') },
    ...['usage', 'accounts', 'voice', 'plugins', 'mcp', 'brain', 'machines', 'resources', 'diagnostics']
      .map(id => ({ name: `settings, ${id} again`, press: `@settings-tab-${id}`, ready: settingsPage(id) })),
  ] },
  panels: { params: 'latency=100', steps: [
    open('the conversation', 't-trace'),
    { name: 'right panel, first time', press: '@panel-toggle', ready: query('@right-panel') },
    ...Object.keys(PANELS).flatMap((kind): Step[] => [
      { name: 'panel list', press: '@right-panel @panel-add', ready: query('@panel-add-menu'), setup: true },
      { name: `panel ${kind}, first time`, press: `@panel-add-menu:not(.closing) [data-value="${kind}"]`, ready: panel(kind) },
    ]),
    ...Object.keys(PANELS).map((kind): Step => ({ name: `panel ${kind}, again`, press: `@panel-tab[data-kind="${kind}"]`, ready: panel(kind) })),
    { name: 'close the panel', press: '@panel-close', ready: gone('@right-panel', '@chat') },
    { name: 'right panel, again', press: '@panel-toggle', ready: query('@right-panel') },
    { name: 'conversation with the panel open', press: page(HISTORY), ready: opened(HISTORY), picture: timeline },
    key('terminal, first time', 'Control+j', query('@terminal-drawer')),
    key('terminal, hidden', 'Control+j', gone('@terminal-drawer', '@chat')),
    key('terminal, again', 'Control+j', query('@terminal-drawer')),
  ] },
  places: { params: 'latency=100', steps: [
    open('the conversation', 't-trace'),
    { name: 'mochis, first time', press: '@sidebar-mochis-open', ready: `${store}.page === 'agents' && ${query('@agents-page')}` },
    { name: 'leave the mochis', press: '@history-back', ready: `${store}.page === 'chat' && ${query('@timeline [data-mid]')} && ${chat}` },
    { name: 'mochis, again', press: '@sidebar-mochis-open', ready: `${store}.page === 'agents' && ${query('@agents-page')}` },
    { name: 'contacts, first time', press: '@rail-contacts', ready: `${store}.page === 'home' && ${query('@home-page, @contact-chat')}` },
    { name: 'leave the contacts', press: '@rail-contacts', ready: `${store}.page === 'chat' && ${chat}` },
    { name: 'contacts, again', press: '@rail-contacts', ready: `${store}.page === 'home' && ${query('@home-page, @contact-chat')}` },
  ] },
  folds: { params: 'latency=1000&run=20', steps: [
    open('the conversation', 't-long-run'),
    { name: 'open the steps', press: '@tool-group-toggle[aria-expanded=false]', ready: `${query('@tool-toggle')} && ${chat}` },
    { name: 'open a step', press: '@tool-toggle[aria-expanded=false]', ready: `${query('@tool-toggle[aria-expanded=true]')} && ${chat}` },
    { name: 'fold a step', press: '@tool-toggle[aria-expanded=true]', ready: `!${query('@tool-toggle[aria-expanded=true]')} && ${chat}` },
    { name: 'fold the steps', press: '@tool-group-toggle[aria-expanded=true]', ready: `!${query('@tool-group-toggle[aria-expanded=true]')} && ${chat}` },
  ] },
  fast: { params: 'latency=1000&heavy=1&council=1', steps: [
    { name: 'a second conversation before the first came', press: page('t-heavy'), andPress: page('t-trace'), ready: opened('t-trace'), picture: timeline },
    { name: 'ten conversations, keys held', keys: Array(10).fill('Alt+ArrowDown'), ready: `${query('@timeline [data-mid]')} && ${chat}`, picture: timeline },
    { name: 'ten back', keys: Array(10).fill('Alt+ArrowUp'), ready: `${query('@timeline [data-mid]')} && ${chat}`, picture: timeline },
    { name: 'the palette and a word at once', keys: ['Control+k', 'r', 'e', 'v'], ready: `${query('@palette-input')}?.value === 'rev' && ${query('@palette')}`, picture: `${query('@palette-input')}?.value ?? ''` },
    { name: 'the palette, left while it opens', keys: ['Escape', 'Control+k', 'Escape'], ready: gone('@palette', '@chat'), picture: `String(!!${query('@palette')})` },
    { name: 'settings and back at once', keys: ['Control+,', 'Escape'], ready: `${store}.page === 'chat' && ${query('@timeline [data-mid]')} && ${chat}`, picture: timeline },
  ] },
  more: { params: 'latency=100&machines=1&subagents=1', steps: [
    { name: 'conversation of another machine, never seen', press: `[data-machine-id="http://builder.test"] ${page('t-scheduler')}`,
      ready: `${query('@thread-title')}?.textContent.includes('scheduler') && ${query('@timeline [data-mid]')} && ${chat}`, picture: timeline },
    { name: 'back to this machine', press: `[data-machine-id="local"] ${page('t-trace')}`, ready: opened('t-trace'), picture: timeline },
    { name: 'the archived ones', press: '@project-archived-toggle', ready: query('@done-thread-open'), setup: true },
    { name: 'archived conversation, never seen', press: '@done-thread-open', ready: `${query('@done-thread-notice')} && ${chat}`, picture: timeline },
    open('conversation with sub-agents', 't-subagents-ask'),
    // The requests of contacts stand over the panel's entries, one behind the other.
    { name: 'the requests set aside', setup: true, ready: gone('@contact-request-notice', '@chat'),
      run: `(async () => { for (let i = 0; i < 9; i++) { ${query('@contact-request-dismiss')}?.click(); await new Promise(done => setTimeout(done, 60)); } })()` },
    { name: 'the panel', press: '@panel-toggle', ready: query('@launch-agents'), setup: true },
    { name: 'its sub-agents', press: '@launch-agents', ready: query('@delegation-surface') },
    { name: 'conversation of a sub-agent', press: '@activity-open-subagent', ready: `${query('@delegation-back-parent')} && ${query('@timeline [data-mid]')} && ${chat}`, picture: timeline },
    { name: 'back to its parent', press: '@delegation-back-parent', ready: opened('t-subagents-ask'), picture: timeline },
    { name: 'widen the panel, dragged', press: '@panel-resize', drag: -200, ready: query('@right-panel') },
    { name: 'widen the list, dragged', press: '@sidebar-resize', drag: 100, ready: query('@sidebar') },
  ] },
  pictures: { params: 'latency=100&pictures=1', steps: [
    open('conversation', 't-trace'),
    { name: 'conversation with pictures, never seen', press: page(PICTURES), ready: `document.querySelectorAll('[data-testid=image-box][data-state=shown]').length === 3 && ${opened(PICTURES)}`, picture: timeline },
    open('conversation, seen', 't-trace'),
    { name: 'conversation with pictures, seen', press: page(PICTURES), ready: `document.querySelectorAll('[data-testid=image-box][data-state=shown]').length === 3 && ${opened(PICTURES)}`, picture: timeline },
    { name: 'a picture', press: '@image-open', ready: query('@image-viewer') },
    { name: 'the next one', keys: ['ArrowRight'], ready: `${query('@image-viewer-position')}?.textContent.trim().startsWith('2') && ${query('@image-viewer')}` },
    key('leave the picture', 'Escape', gone('@image-viewer', '@chat')),
  ] },
  'list-7000': { params: 'latency=100&list=7000', steps: [
    open('conversation', 't-trace'),
    open('conversation, seen', HISTORY),
    { name: 'a name that changes in the list', run: `__bench.store.client.call('threads.update', { threadId: 't-trace', title: 'Another name' })`,
      ready: `${query(page('t-trace'))}?.textContent.includes('Another name') && ${query('@sidebar')}` },
    { name: 'fold the sidebar', press: '@sidebar-toggle', ready: chat, setup: true },
    { name: 'the list drawn again', press: '@sidebar-toggle', ready: `${query('@thread-row')} && ${query('@sidebar')}` },
    { name: 'the list, wheel', press: '@project-row', wheel: 400, ready: query('@sidebar') },
    { name: 'the list, wheel back', press: '@project-row', wheel: -400, ready: `${query(page('t-trace'))} && ${query('@sidebar')}`, setup: true },
    { name: 'fold a project', press: '@project-row', ready: `${query('@project-row[aria-expanded=false]')} && ${query('@sidebar')}` },
    { name: 'unfold a project', press: '@project-row[aria-expanded=false]', ready: `!${query('@project-row[aria-expanded=false]')} && ${query('@sidebar')}` },
    { name: 'activity', press: '@nav-activity', ready: query('@activity-list') },
    { name: 'back to the conversations', press: '@nav-activity', ready: `!${query('@activity-list')} && ${query('@thread-row')} && ${chat}` },
    key('palette', 'Control+k', query('@palette')),
    { name: 'first letter', keys: ['f'], ready: `${query('@palette-input')}.value === 'f' && ${query('@palette')}` },
    { name: 'second letter', keys: ['i'], ready: `${query('@palette-input')}.value === 'fi' && ${query('@palette')}` },
    shut('@palette'),
    { name: 'new conversation', press: '@new-thread', ready: `!${store}.openThread && ${query('@composer-input')} && ${chat}` },
  ] },
  'phone/threads': { phone: true, params: 'latency=1000&heavy=1', steps: [
    { ...phoneBack('to the list, first time'), setup: true },
    phoneOpen('conversation, never seen', 't-trace'), phoneBack('back to the list, arrow'),
    phoneOpen('conversation, seen', 't-trace'),
    { name: 'back to the list, system', run: 'history.back()', ready: listed },
    phoneOpen('very long conversation, never seen', HISTORY), phoneBack('back from a long one'),
    phoneOpen('very long conversation, seen', HISTORY),
    { name: 'back to the list, app', run: '__bench.back()', ready: listed },
    phoneOpen('heavy conversation, never seen', 't-heavy'), phoneBack('back from a heavy one'),
    ...menu('what to start', '@mobile-new', '@mobile-new-thread').slice(0, 1),
    { name: 'new conversation', press: '@mobile-new-thread', ready: `${query('@composer-input')}?.checkVisibility() && ${chat}` },
  ] },
  'phone/places': { phone: true, params: 'latency=100&mochi=1', steps: [
    { ...phoneBack('to the list, first time'), setup: true },
    tab('limits', list), tab('activity', list), tab('agents', `[...document.querySelectorAll('.rail')].find(rail => rail.checkVisibility())`), tab('conversations', list),
    { ...tab('limits', list), name: 'tab limits, again' }, { ...tab('activity', list), name: 'tab activity, again' },
    { ...tab('conversations', list), name: 'tab conversations, again' },
    { name: 'search, first time', press: '@mobile-search-open', ready: query('@palette') }, shut('@palette', '.mobile-list'),
    { name: 'search, again', press: '@mobile-search-open', ready: query('@palette') }, shut('@palette', '.mobile-list'),
    { name: 'contacts, first time', press: '@mobile-contacts', ready: query('@home-page') },
    { name: 'leave the contacts', press: '@mobile-contacts-leave', ready: listed },
  ] },
  'phone/settings': { phone: true, params: 'latency=100', steps: [
    { ...phoneBack('to the list, first time'), setup: true },
    { name: 'settings, first time', press: '@mobile-settings', ready: query('@mobile-settings-home') },
    ...SETTINGS.filter(id => id !== 'keyboard' && id !== 'machines').flatMap((id): Step[] => [
      { name: `settings, ${id}`, press: `@settings-tab-${id}`, ready: query('@mobile-settings-detail') },
      { name: 'settings, back to its list', press: '@mobile-settings-back', ready: `!${query('@mobile-settings-detail')} && ${query('@mobile-settings-home')}` },
    ]),
    { name: 'leave settings', press: '@mobile-settings-leave', ready: listed },
    { name: 'settings, again', press: '@mobile-settings', ready: query('@mobile-settings-home') },
  ] },
  'phone/sheets': { phone: true, params: 'latency=100', steps: [
    { ...phoneBack('to the list, first time'), setup: true },
    phoneOpen('the conversation', 't-trace'),
    ...menu('model sheet', '@composer-picker', '@composer-picker-menu'),
    ...menu('options sheet', '@composer-options', '@composer-options-sheet'),
    ...menu('conversation sheet', '@thread-menu-trigger', '@thread-menu-trigger-menu'),
    { name: 'right panel, first time', press: '@panel-toggle', ready: query('@right-panel') },
    { name: 'close the panel', press: '@panel-close', ready: gone('@right-panel', '@chat') },
    { name: 'right panel, again', press: '@panel-toggle', ready: query('@right-panel') },
  ] },
  'phone/fast': { phone: true, params: 'latency=1000&heavy=1', steps: [
    { ...phoneBack('to the list, first time'), setup: true },
    { ...phoneOpen('a second conversation before the first came', 't-trace'), press: '@mobile-thread-t-heavy', andPress: '@mobile-thread-t-trace' },
    { name: 'back, then the same one at once', press: '@mobile-back', andPress: '@mobile-thread-t-trace', ready: `${opened('t-trace')} && !${query('.mobile-list:not(.covered)')} && ${chat}`, picture: timeline },
    { ...phoneBack('to the list'), setup: true },
    { name: 'settings, left while they slide in', ready: `!${query('@mobile-settings-home')} && ${listed}`,
      run: `(async () => { ${query('@mobile-settings')}.click(); for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame); history.back(); })()` },
  ] },
  'phone/list-7000': { phone: true, params: 'latency=100&list=7000', steps: [
    { ...phoneBack('to the list, first time') },
    phoneOpen('conversation, never seen', HISTORY), phoneBack('back to the list'),
    phoneOpen('conversation, seen', HISTORY), phoneBack('back to the list, again'),
    tab('activity', list), tab('conversations', list),
    { name: 'search', press: '@mobile-search-open', ready: query('@palette') },
    { name: 'first letter', keys: ['f'], ready: `${query('@palette-input')}.value === 'f' && ${query('@palette')}` },
  ] },
};
