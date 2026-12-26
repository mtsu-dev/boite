import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import { DEVICE_STORAGE_KEY, deviceKey, dropDeviceKey, forgetLoadedKey, heldDeviceKey } from './device-key';

afterEach(() => {
  localStorage.clear();
  forgetLoadedKey();
});

test('machines connecting at once get one key between them, kept for the next start', async () => {
  const [first, second, third] = await Promise.all([deviceKey(), deviceKey(), deviceKey()]);
  expect(new Set([first.id, second.id, third.id]).size).toBe(1);
  expect(first.id).toMatch(/^[0-9a-f]{64}$/);
  forgetLoadedKey();
  expect(heldDeviceKey()?.id).toBe(first.id);
});

test('a refusal about a removed key drops it, and one about an older key leaves a newer one alone', async () => {
  const old = await deviceKey();
  // Another window was added again meanwhile, with a key of its own.
  localStorage.removeItem(DEVICE_STORAGE_KEY);
  forgetLoadedKey();
  const fresh = await deviceKey();
  expect(fresh.id).not.toBe(old.id);
  dropDeviceKey(old.id);
  expect(heldDeviceKey()?.id).toBe(fresh.id);
  dropDeviceKey(fresh.id);
  expect(localStorage.getItem(DEVICE_STORAGE_KEY)).toBeNull();
});

test('a launch names the key it holds without the signing code, and a key kept without its id gets it', async () => {
  const key = await deviceKey();
  let loaded = 0;
  vi.resetModules();
  vi.doMock('@noble/ed25519', (original) => { loaded += 1; return original(); });
  onTestFinished(() => { vi.doUnmock('@noble/ed25519'); vi.resetModules(); });
  const launch = await import('./device-key');
  expect(await launch.heldDeviceId()).toBe(key.id);
  expect(loaded).toBe(0);

  const { id, ...older } = JSON.parse(localStorage.getItem(DEVICE_STORAGE_KEY)!) as Record<string, string>;
  expect(id).toBe(key.id);
  localStorage.setItem(DEVICE_STORAGE_KEY, JSON.stringify(older));
  expect(await launch.heldDeviceId()).toBe(key.id);
  expect(loaded).toBe(1);
  expect(JSON.parse(localStorage.getItem(DEVICE_STORAGE_KEY)!)).toEqual({ ...older, id: key.id });
});
