import { afterEach, expect, test, vi } from 'vitest';
import { installExternalLinks, openExternal } from './links';

afterEach(() => {
  document.body.innerHTML = '';
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

function click(href: string): void {
  document.body.innerHTML = `<main><a href="${href}">go</a></main>`;
  const root = document.querySelector('main')!;
  const uninstall = installExternalLinks(root);
  // jsdom cannot navigate: the document stops the default after the listener under test ran.
  const stop = (event: Event) => event.preventDefault();
  document.addEventListener('click', stop);
  root.querySelector('a')!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 }));
  document.removeEventListener('click', stop);
  uninstall();
}

test('the app hands web, mail and Steam game links to the system, nothing else', async () => {
  const invoke = vi.fn(async () => {});
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { invoke };
  for (const href of ['https://example.test/', 'mailto:a@example.test', 'steam://run/480']) {
    click(href);
    await vi.waitFor(() => expect(invoke).toHaveBeenLastCalledWith('plugin:opener|open_url', expect.objectContaining({ url: href }), undefined));
  }
  invoke.mockClear();
  click('steam://run/480//-dev');
  click('ms-msdt:/id');
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(invoke).not.toHaveBeenCalled();
});

test('a browser opens a Steam link itself instead of in a blank tab', () => {
  const open = vi.spyOn(window, 'open').mockImplementation(() => null);
  click('steam://run/480');
  expect(open).not.toHaveBeenCalled();
  click('https://example.test/');
  expect(open).toHaveBeenCalledWith('https://example.test/', '_blank', 'noopener,noreferrer');
  open.mockRestore();
});

test('a direct caller cannot pass launch arguments to Steam: the shell scope cannot pin them', async () => {
  const invoke = vi.fn(async () => {});
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = { invoke };
  await openExternal('steam://run/480//-console');
  await openExternal('STEAM://open/console');
  // A URL parser drops leading spaces and every tab or line break before reading the scheme.
  for (const url of [' steam://run/480//-console', 'ste\tam://run/480//-console', '\nsteam://run/480', 'steam://run/480\t']) await openExternal(url);
  expect(invoke).not.toHaveBeenCalled();
  await openExternal('steam://run/480');
  expect(invoke).toHaveBeenCalledWith('plugin:opener|open_url', expect.objectContaining({ url: 'steam://run/480' }), undefined);
});
