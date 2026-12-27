// The keyboard of a page goes back to the window by Escape, and by Tab past its last field or before its first one.
// The page can say these words itself: all they do is take the keyboard from it, or say who has it.
(() => {
  const port = window.ipc;
  const say = port.postMessage.bind(port);
  const fields = 'a[href],area[href],button,input,select,textarea,iframe,summary,audio[controls],video[controls],[contenteditable],[tabindex]';
  const stops = () => [...document.querySelectorAll(fields)].filter((one) => one.tabIndex >= 0 && !one.disabled && one.getClientRects().length > 0);
  window.addEventListener('focus', () => say('in'));
  window.addEventListener('blur', () => say(document.hasFocus() ? 'in' : 'out'));
  if (document.hasFocus()) say('in');
  window.addEventListener('keydown', (event) => {
    if (event.defaultPrevented || event.isComposing || event.ctrlKey || event.altKey || event.metaKey) return;
    if (event.key === 'Escape') return document.fullscreenElement ? undefined : say('escape');
    if (event.key !== 'Tab') return;
    const all = stops();
    const at = document.activeElement;
    const none = !at || at === document.body || at === document.documentElement;
    const leaves = event.shiftKey ? none || at === all[0] : !all.length || at === all[all.length - 1];
    if (!leaves) return;
    event.preventDefault();
    say(event.shiftKey ? 'before' : 'after');
  });
})();
