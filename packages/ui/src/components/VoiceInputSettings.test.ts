import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import VoiceInputSettings from './VoiceInputSettings.svelte';
import { VOICE_STORAGE_KEY, voice } from '../lib/voice-prefs.svelte';

const shell = vi.hoisted(() => ({ linux: false }));
vi.mock('../lib/shell-platform', async (original) => ({ ...await original<typeof import('../lib/shell-platform')>(), linuxShell: () => shell.linux }));

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; shell.linux = false; });

test('the Linux app keeps Test microphone off and says where dictation set up here works', () => {
  shell.linux = true;
  mounted = mount(VoiceInputSettings, { target: document.body });
  flushSync();
  expect(document.querySelector<HTMLButtonElement>('[data-testid="voice-microphone-test"]')!.disabled).toBe(true);
  expect(document.querySelector('[data-testid="voice-linux-app"]')?.textContent).toContain('open Boite in a browser or on a paired phone');
});

test('elsewhere the test runs and no Linux note shows', () => {
  mounted = mount(VoiceInputSettings, { target: document.body });
  flushSync();
  expect(document.querySelector<HTMLButtonElement>('[data-testid="voice-microphone-test"]')!.disabled).toBe(false);
  expect(document.querySelector('[data-testid="voice-linux-app"]')).toBeNull();
});

test('Raw audio is on by default and its switch keeps the choice on this device', () => {
  localStorage.removeItem(VOICE_STORAGE_KEY); voice.load();
  mounted = mount(VoiceInputSettings, { target: document.body });
  flushSync();
  const raw = document.querySelector<HTMLInputElement>('[data-testid="voice-raw-audio"]')!;
  expect(raw.checked).toBe(true);
  raw.click(); flushSync();
  expect(voice.current.rawAudio).toBe(false);
  expect(JSON.parse(localStorage.getItem(VOICE_STORAGE_KEY)!).rawAudio).toBe(false);
  voice.setRawAudio(true);
});
