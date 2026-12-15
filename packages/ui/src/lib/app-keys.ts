// Owns window keyboard routing, including keys handled differently from palette commands.
import type { KeybindingCommand } from '@boite/contracts';
import { runCommand } from './commands.svelte';
import { errorText } from './errors';
import { closeTabs } from './panel-close';
import { dropPaletteKeys, holdPaletteKeys } from './palette-typeahead';
import { pressedInTerminal, terminalKey } from './keybindings';
import { rightPanel } from './right-panel.svelte';
import { isQuitChord, type QuitHold } from './quit-hold';
import type { Store } from './store.svelte';
import { setZoom, stepZoom, wantedZoom, ZOOM_DEFAULT, zoomKey } from './zoom';

type AppKeyDependencies = {
  store: Store;
  inShell: boolean;
  modal: boolean;
  quitHold: Pick<QuitHold, 'press'> | null;
};
type AppKeyCommand = (event: KeyboardEvent, store: Store) => void;

/** A key that belongs to whatever the user is typing in. */
function typing(event: KeyboardEvent): boolean {
  const target = event.target;
  return target instanceof HTMLElement &&
    (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName));
}

function panelKey(kind: 'changes' | 'files' | 'tasks'): AppKeyCommand {
  return (event, store) => {
    // Paired devices read the working tree, but not the project's todos.
    if (!store.openThread || (kind === 'tasks' && !store.owner)) return;
    event.preventDefault();
    // A surface opened from settings must also bring its chat into view.
    if (store.page !== 'chat') {
      store.showChat();
      store.panel.open(kind);
    } else store.panel.toggleKind(kind);
  };
}

const appKeyCommands = new Map<KeybindingCommand, AppKeyCommand>([
  ['palette', (event, store) => {
    event.preventDefault();
    if (store.paletteOpen) {
      store.paletteOpen = false;
      // Shut again before it drew: the keyboard goes back where it was.
      dropPaletteKeys();
      return;
    }
    store.paletteOpen = true;
    holdPaletteKeys(() => store.paletteOpen, () => { store.paletteOpen = false; });
  }],
  ['panel', (event, store) => {
    if (!store.openThread) return;
    event.preventDefault();
    store.togglePanel();
  }],
  ['browser', (event, store) => {
    if (!store.openThread) return;
    event.preventDefault();
    const open = store.panel.surfaces.find(surface => surface.kind === 'agent-browser');
    if (open) store.panel.activate(open.id);
    else store.panel.open('agent-browser');
  }],
  ['changes', panelKey('changes')],
  ['files', panelKey('files')],
  ['tasks', panelKey('tasks')],
  ['close-surface', (event, store) => {
    // Close the active surface only while its panel is showing. A text field gives Ctrl+W no meaning of its own, and
    // the keyboard stays in the message box when a panel key opens a surface, so only a field that took the key keeps it.
    const active = store.panel.activeSurfaceId;
    if (!store.panelOpen || !active || event.defaultPrevented) return;
    event.preventDefault();
    void closeTabs(store.panel, 'close', active);
  }],
  // The composer stashes first; the window only suppresses the browser's save dialog.
  ['stash', event => { event.preventDefault(); }],
  // The composer already saw and handled this key before the window did.
  ['send-and-draft', () => {}],
]);

function handleShellKey(event: KeyboardEvent, deps: AppKeyDependencies): boolean {
  if (deps.quitHold && isQuitChord(event)) {
    event.preventDefault();
    deps.quitHold.press();
    return true;
  }
  // Browser surfaces own their zoom; browser tabs keep native zoom.
  const zoom = deps.inShell ? zoomKey(event) : null;
  if (zoom === null || (event.target instanceof Element && event.target.closest('[data-testid=browser-surface]'))) return false;
  event.preventDefault();
  void setZoom(zoom === 0 ? ZOOM_DEFAULT : stepZoom(wantedZoom(), zoom)).catch((error: unknown) => {
    deps.store.error = errorText(error);
  });
  return true;
}

function activeWork(store: Store): boolean {
  return store.busy || store.openThread?.activity?.goal?.status === 'active' || store.openThread?.activity?.loop?.status === 'active';
}

function handleEscape(event: KeyboardEvent, store: Store): void {
  if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return;
  if (store.sidebarOpen) store.sidebarOpen = false;
  // A panel lying over the chat (a phone's sheet, a narrow window's card) is an overlay: Escape shuts it, as its X does.
  else if (!typing(event) && store.panelOpen && rightPanel.over) {
    event.preventDefault();
    store.panel.hide();
  // Settings is a screen over the threads: Escape leaves it as its back chevron does (SettingsShell.svelte).
  } else if (!typing(event) && store.page === 'settings') {
    event.preventDefault();
    store.showChat();
    store.sidebarCollapsed = false;
  } else if (!typing(event) && store.page === 'chat' && activeWork(store)) {
    event.preventDefault();
    void store.stop();
  }
}

/** The moves along the list, which run on arrows by default. */
const LIST_MOVES = new Set<KeybindingCommand>(['thread-previous', 'thread-next', 'waiting-previous', 'waiting-next', 'project-previous', 'project-next']);
/** Every key that takes the keyboard elsewhere in the window: none may lead it out of an open modal dialog. */
const NAVIGATION = new Set<KeybindingCommand>([...LIST_MOVES, 'region-next', 'region-previous', 'focus-composer']);

function inModal(event: KeyboardEvent): boolean {
  return event.target instanceof Element && event.target.closest('[aria-modal=true], dialog[open]') !== null;
}

/**
 * True while something with arrows of its own has the keys: the palette, an
 * open menu, listbox or picker, the message box's slash or mention list, or a
 * text field other than the message box (an editor selects with Alt+Shift+arrows).
 * Alt with an arrow is then theirs, never a jump to another conversation.
 */
function arrowsTaken(event: KeyboardEvent, store: Store): boolean {
  if (event.defaultPrevented || store.paletteOpen) return true;
  const target = event.target instanceof Element ? event.target : null;
  if (!target) return false;
  if (target.closest('[role=menu], [role=menubar], [role=listbox], [role=combobox], [role=tree], [role=grid], [role=dialog], [aria-modal=true], [popover]')) return true;
  const box = target.closest('[data-region=composer]');
  if (!box) return typing(event) || target.closest('[contenteditable]:not([contenteditable=false])') !== null;
  return box.querySelector('[role=listbox]') != null;
}

/** Keep shell keys ahead of dialogs, then dispatch the user's keyboard table. */
export function handleAppKey(event: KeyboardEvent, deps: AppKeyDependencies): void {
  if (handleShellKey(event, deps)) return;
  // Each modal answers its own keys during capture before this window listener.
  if (deps.modal) return;
  // From a terminal's screen the page runs what that key reaches there: a key limited to a terminal, never one kept outside it.
  const command = pressedInTerminal(event) ? terminalKey(deps.store.bindings, event).page : deps.store.commandForKey(event);
  if (command === null) {
    handleEscape(event, deps.store);
    return;
  }
  if (NAVIGATION.has(command) && inModal(event)) return;
  if (LIST_MOVES.has(command) && arrowsTaken(event, deps.store)) return;
  const handle = appKeyCommands.get(command);
  if (handle) {
    handle(event, deps.store);
    return;
  }
  event.preventDefault();
  runCommand(deps.store, command, deps.inShell);
}
