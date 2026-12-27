import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Message } from '@boite/contracts';
import WakeMarker, { type WakeKind } from './WakeMarker.svelte';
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

test('a turn that goes on by itself says why, once and in the reader\'s language', async () => {
  await setLocaleSetting('fr');
  const said = (displayText: string, kind: WakeKind = 'resume') => {
    const message = { id: 'm-why', threadId: 't-1', turnId: 'turn-why', role: 'system', state: 'complete', createdAt: 1,
      parts: [{ type: 'text', text: 'What the agent was told.', displayText }] } as Message;
    const shown = mount(WakeMarker, { target: document.body, props: { message, kind } });
    flushSync();
    const words = ['wake-origin', 'wake-result'].map((id) => document.querySelector(`[data-testid=${id}]`)?.textContent ?? '').join('|');
    unmount(shown, { outro: false });
    return words;
  };
  expect(said('Resumed after an error')).toBe('Reprise après une erreur|');
  expect(said('Resumed after the Claude 2.1.0 update')).toBe('Reprise après la mise à jour de Claude 2.1.0|');
  expect(said('Resumed: the Codex update failed')).toBe('Reprise : la mise à jour de Codex a échoué|');
  expect(said('Scheduled wake', 'background')).toBe('Réveil programmé|');
  expect(said('Just created', 'event')).toBe("Réveil|Vient d'être créé");
  expect(said('3 project events', 'event')).toBe('Réveil|3 événements de projet');
  expect(said('Routine · Morning brief', 'routine')).toBe('Routine|Point du matin');
  expect(said('Routine · Read the tickets', 'routine')).toBe('Routine|Read the tickets');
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
