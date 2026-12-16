import { expect, test } from 'bun:test';
import { browserTabFor } from '@boite/contracts';
import { BROWSER_USER_HOLD_MS as USER_HOLD_MS } from '@boite/contracts';
import { isUserGesture, userHoldError } from '../src/browser/user-hold.ts';

test('a tab the user clicked or typed in refuses the agent\'s page actions for a while, and answers its reads', () => {
  const tab = { id: 'browser:1', userAt: 1_000 };
  expect(userHoldError(tab, { kind: 'fill', selector: '#email', text: 'a' }, 2_000)?.message).toContain('the user is using browser tab browser:1');
  expect(userHoldError(tab, { kind: 'click', selector: '#go' }, 1_000 + USER_HOLD_MS - 1)).not.toBeNull();
  expect(userHoldError(tab, { kind: 'open', url: 'https://a.example/', reuse: true }, 2_000)).not.toBeNull();
  expect(userHoldError(tab, { kind: 'snapshot' }, 2_000)).toBeNull();
  expect(userHoldError(tab, { kind: 'screenshot' }, 2_000)).toBeNull();
  expect(userHoldError(tab, { kind: 'evaluate', expression: 'document.title' }, 2_000)).toBeNull();
  expect(userHoldError(tab, { kind: 'click', selector: '#go' }, 1_000 + USER_HOLD_MS)).toBeNull();
  expect(userHoldError({ id: 'browser:2' }, { kind: 'click', selector: '#go' }, 2_000)).toBeNull();
  // A pointer passing over the view or a panel resized on its own is nobody's gesture.
  expect(isUserGesture({ kind: 'pointer', action: 'move', x: 0, y: 0, width: 1, height: 1 })).toBe(false);
  expect(isUserGesture({ kind: 'viewport', width: 800, height: 600, fit: true, follow: true })).toBe(false);
  expect(isUserGesture({ kind: 'pointer', action: 'move', x: 0, y: 0, width: 1, height: 1, buttons: 1 })).toBe(true);
  expect(isUserGesture({ kind: 'text', text: 'hunter2' })).toBe(true);
});

test('the tab a question\'s page matches: the same address, then the same path, then the same site, the active one on a tie', () => {
  const tab = (url: string, active = false) => ({ url, active });
  const exact = tab('https://shop.example/login?next=1'), path = tab('https://shop.example/login/'), site = tab('https://www.shop.example/account', true);
  expect(browserTabFor([site, path, exact], 'https://shop.example/login?next=1')).toBe(exact);
  expect(browserTabFor([site, path], 'https://shop.example/login?next=1')).toBe(path);
  expect(browserTabFor([tab('https://shop.example/a'), site], 'https://shop.example/login')).toBe(site);
  expect(browserTabFor([tab('https://other.example/login', true)], 'https://shop.example/login')).toBeUndefined();
  expect(browserTabFor([tab('https://shop.example/login')], 'not a url')).toBeUndefined();
});
