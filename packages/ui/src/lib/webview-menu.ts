/*
 * The desktop webview's own page menu stays closed.
 *
 * A right click the app answers nowhere opened the webview's page menu: Back,
 * Forward and Stop, which never apply to the app, and Reload, which throws the
 * whole window's state away from one stray click. Rows, tabs and file links
 * open their own menus (ContextMenu.svelte); everywhere else nothing opens.
 * A text field keeps the system menu for cut, copy and paste, and so does a
 * click on selected text, for its Copy. Shift with a right click on a
 * terminal is its way to the system menu (terminal-session.svelte.ts).
 */

function editable(target: Element): boolean {
  return target.closest('input, textarea, [contenteditable]:not([contenteditable="false"])') !== null;
}

function onSelection(target: Element): boolean {
  const selection = target.ownerDocument.getSelection();
  if (!selection || selection.isCollapsed || !selection.toString().trim()) return false;
  for (let index = 0; index < selection.rangeCount; index++) {
    if (selection.getRangeAt(index).intersectsNode(target)) return true;
  }
  return false;
}

export function quietWebviewMenu(root: Document = document): () => void {
  const quiet = (event: MouseEvent) => {
    if (event.defaultPrevented) return;
    const target = event.target instanceof Element ? event.target : event.target instanceof Node ? event.target.parentElement : null;
    if (!target || editable(target) || onSelection(target)) return;
    if (event.shiftKey && target.closest('.xterm')) return;
    event.preventDefault();
  };
  // Bubbling, after every handler of the page: one that opened the app's menu has already said so.
  root.addEventListener('contextmenu', quiet);
  return () => root.removeEventListener('contextmenu', quiet);
}
