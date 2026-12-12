/**
 * Focus and select an input the moment it appears, for inline rename fields.
 * Now, not at the next frame: on a busy page a frame comes late, and the keys
 * typed right after the click went to the page and were lost. A field that
 * cannot take the focus yet (not laid out) tries again at the next frame.
 */
export function focusOnMount(node: HTMLInputElement | HTMLTextAreaElement): void {
  const take = () => {
    node.focus();
    if ('select' in node) node.select();
    return document.activeElement === node;
  };
  if (!take()) requestAnimationFrame(take);
}
