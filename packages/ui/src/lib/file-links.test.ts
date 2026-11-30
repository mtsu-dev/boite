import { expect, test } from 'vitest';
import { fileLinkHtml, fileKind, foreignPath } from './file-links';

test('a file link reads as the agent wrote it, folder included, and knows its kind', () => {
  const host = document.createElement('div');
  host.innerHTML = fileLinkHtml('N:\\dev\\orbitkit\\orbitkit-setup.exe', 'N:\\dev\\orbitkit\\orbitkit-setup.exe', 'N:\\dev\\orbitkit\\orbitkit-setup.exe', undefined);
  const link = host.querySelector<HTMLAnchorElement>('a.file-link')!;
  // The reported case: the name alone, the folder hidden, read as a different thing than the agent wrote.
  expect(link.textContent).toBe('N:\\dev\\orbitkit\\orbitkit-setup.exe');
  expect(link.children).toHaveLength(0);
  expect(link.dataset.kind).toBe('program');
  host.innerHTML = fileLinkHtml('novelai/sheet-02.png:3', 'novelai/sheet-02.png:3', 'novelai/sheet-02.png', 3);
  expect(host.textContent).toBe('novelai/sheet-02.png:3');
  // A Markdown link keeps the agent's words and shows its path on hover.
  host.innerHTML = fileLinkHtml('the notes', 'notes.md', 'notes.md', 4);
  expect(host.textContent).toBe('the notes');
  expect(host.querySelector<HTMLAnchorElement>('a')!.title).toBe('notes.md');
  expect(host.querySelector<HTMLElement>('a')!.dataset).toMatchObject({ filePath: 'notes.md', fileLine: '4', kind: 'doc' });
  expect(['src/', 'shot.PNG', 'run.ps1', 'Makefile', 'a.tar.gz', 'lib.rs', 'LICENSE', 'docs'].map(fileKind)).toEqual(['folder', 'image', 'program', 'code', 'archive', 'code', 'doc', 'folder']);
});

test('only a drive path in a thread on Linux or macOS belongs to the computer showing the chat', () => {
  expect(foreignPath('N:\\dev\\game.exe', 'linux')).toBe(true);
  expect(foreignPath('c:/dev/game.exe', 'macos')).toBe(true);
  expect(foreignPath('N:\\dev\\game.exe', 'windows')).toBe(false);
  expect(foreignPath('/srv/game', 'linux')).toBe(false);
  expect(foreignPath('N:\\dev\\game.exe', undefined)).toBe(false);
});
