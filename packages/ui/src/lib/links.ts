/**
 * External links leave the app. In the shell WebView2 does nothing with
 * `target="_blank"`, so the click is caught here and the url is handed to the
 * system browser through the opener plugin. In a browser the same click keeps
 * the normal `window.open`, which is what the PWA already did.
 *
 * The markup keeps its `href`, its `target` and its `rel`: a right click still
 * copies the address, and nothing changes for a page rendered outside the shell.
 * The Android app takes the same route: its webview would otherwise load the
 * link in place of the app.
 */

import { appLink, externalHref } from './chat-links';
import { desktopShell, tauriApp } from './shell-platform';


/** Opens a url where the user expects it: the system browser, never this window. */
function urlScheme(url: string): string {
  try {
    return new URL(url).protocol.toLowerCase();
  } catch {
    return '';
  }
}

export async function openExternal(url: string): Promise<void> {
  // The opener scope matches `steam://run/*` with a glob that cannot pin the id, so this is the gate.
  // The scheme is read as a URL parser reads it (leading spaces, tabs and line breaks dropped);
  // the pin is checked on the string as given.
  if (urlScheme(url) === 'steam:' && !appLink(url)) return;
  if (tauriApp()) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
    return;
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}

/**
 * Shows a file in the system file manager, selected. Only the shell on its own
 * core can: the path is on this computer, and the opener plugin allows this
 * one command. Nothing is opened or run, so a file an agent wrote cannot
 * execute through here.
 */
export async function revealFile(path: string): Promise<void> {
  if (!desktopShell()) throw new Error('showing a file in its folder needs the desktop app');
  const { revealItemInDir } = await import('@tauri-apps/plugin-opener');
  await revealItemInDir(path);
}

/**
 * Opens a file Boite itself owns, the keybindings file, in the app the system
 * gives its type. The shell's capability only lets a file with that name
 * through, so an agent's file cannot be run from here.
 */
export async function openOwnFile(path: string): Promise<void> {
  if (!desktopShell()) throw new Error('opening a file needs the desktop app');
  const { openPath } = await import('@tauri-apps/plugin-opener');
  await openPath(path);
}

/**
 * One bubbling listener on the document body for every `http(s)` link the UI
 * shows, the markdown answers and the account login links included, those of
 * the overlays rendered beside the app root as well. A modified
 * click (ctrl, shift, meta or the middle button) is left to the browser, and so
 * is a link that points back at this same origin.
 */
export function installExternalLinks(root: HTMLElement): () => void {
  const onclick = (event: MouseEvent): void => {
    if (event.defaultPrevented) return;
    if (event.button !== 0 || (!tauriApp() && (event.ctrlKey || event.shiftKey || event.metaKey))) return;
    const target = event.target;
    if (!(target instanceof Element)) return;
    const anchor = target.closest('a[href]');
    if (!(anchor instanceof HTMLAnchorElement)) return;

    const href = anchor.getAttribute('href') ?? '';
    if (!externalHref(href)) return;
    // A browser hands an app link (`steam://`) to the system itself; a new tab would stay blank.
    if (appLink(href) && !tauriApp()) return;
    let origin: string;
    try {
      origin = new URL(href).origin;
    } catch {
      return;
    }
    if (origin === window.location.origin && !tauriApp()) return;

    event.preventDefault();
    void openExternal(href);
  };

  // Let text-selection guards cancel the gesture before opening its link.
  root.addEventListener('click', onclick);
  return () => root.removeEventListener('click', onclick);
}
