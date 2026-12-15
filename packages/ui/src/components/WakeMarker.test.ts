import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
import WakeMarker from './WakeMarker.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';

let running: Record<string, unknown> | null = null;
afterEach(async () => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  await setLocaleSetting('en');
});

test('the divider of a turn resumed after a restart reads in the reader\'s language, not the core\'s English label', async () => {
  await setLocaleSetting('fr');
  const message = { id: 'm-resume', threadId: 't-1', turnId: 'turn-resume', role: 'system', state: 'complete', createdAt: 1,
    parts: [{ type: 'text', text: 'Resumed after a restart' }] } as Message;
  running = mount(WakeMarker, { target: document.body, props: { message, kind: 'resume' } });
  flushSync();
  const label = document.querySelector('[data-testid=wake-marker]')!.textContent;
  expect(label).not.toContain('Resumed after a restart');
  expect(document.querySelector('[data-testid=wake-origin]')!.textContent).toBe('Reprise après un redémarrage');
});

test('a BoiteOS job\'s wake reads Job ended in the reader\'s language, under background work', async () => {
  await setLocaleSetting('fr');
  const message = { id: 'm-job', threadId: 't-1', turnId: 'turn-job', role: 'system', state: 'complete', createdAt: 1,
    parts: [{ type: 'text', text: 'A BoiteOS job this thread started ended; BoiteOS has marked it read.\n\nJob j1:\nok', displayText: 'Job ended' }] } as Message;
  running = mount(WakeMarker, { target: document.body, props: { message, kind: 'background' } });
  flushSync();
  expect(document.querySelector('[data-testid=wake-origin]')!.textContent).toBe('Travail en arrière-plan terminé');
  expect(document.querySelector('[data-testid=wake-marker]')!.textContent).toContain('Tâche terminée');
  expect(document.querySelector('[data-testid=wake-marker]')!.textContent).not.toContain('Job ended');
});
