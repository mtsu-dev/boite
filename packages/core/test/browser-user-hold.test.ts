import { expect, test } from 'bun:test';
import { BROWSER_USER_HOLD_MS as USER_HOLD_MS, browserTabFor, isUserGesture } from '@boite/contracts';
import { callerAction, userHoldError } from '../src/browser/user-hold.ts';

test('a tab the user clicked or typed in refuses the agent\'s page actions for a while, and answers its reads', () => {
  const tab = { id: 'browser:1', userAt: 1_000 };
  expect(userHoldError(tab, { kind: 'fill', selector: '#email', text: 'a' }, 2_000)?.message).toContain('the user is using browser tab browser:1');
  expect(userHoldError(tab, { kind: 'click', selector: '#go' }, 1_000 + USER_HOLD_MS - 1)).not.toBeNull();
  expect(userHoldError(tab, { kind: 'open', url: 'https://a.example/', reuse: true }, 2_000)).not.toBeNull();
  expect(userHoldError(tab, { kind: 'close' }, 2_000)).not.toBeNull();
  expect(userHoldError(tab, { kind: 'close', manual: true }, 2_000)).toBeNull();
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

test('the tab a question\'s page matches: the same address, then the same page with what the question names, then a sign-in wall coming back to it, the active one on a tie', () => {
  const tab = (url: string, active = false) => ({ url, active });
  const exact = tab('https://shop.example/login?next=1'), path = tab('http://www.shop.example/login/'), site = tab('https://www.shop.example/account', true);
  expect(browserTabFor([site, path, exact], 'https://shop.example/login?next=1')).toBe(exact);
  expect(browserTabFor([site, path], 'https://shop.example/login')).toBe(path);
  // Another page of the same site is another page: another pull request, another local server.
  expect(browserTabFor([tab('https://shop.example/a'), site], 'https://shop.example/login')).toBeUndefined();
  expect(browserTabFor([tab('https://github.com/acme/app/pull/12', true)], 'https://github.com/acme/app/pull/13')).toBeUndefined();
  expect(browserTabFor([tab('http://localhost:5173/settings', true)], 'http://localhost:3000/settings')).toBeUndefined();
  // The page sent the agent to sign in first, and says where it comes back.
  const wall = tab('https://accounts.shop.example/signin?continue=https%3A%2F%2Fshop.example%2Forders'), local = tab('https://shop.example/login?next=%2Forders%2F');
  expect(browserTabFor([wall], 'https://shop.example/orders')).toBe(wall);
  expect(browserTabFor([site, local], 'https://shop.example/orders')).toBe(local);
  expect(browserTabFor([tab('https://shop.example/login?next=%2Fcart'), site], 'https://shop.example/orders')).toBeUndefined();
  // A return path is read against the wall's own origin, never the question's.
  expect(browserTabFor([tab('https://other.example/login?next=%2F')], 'https://shop.example/')).toBeUndefined();
  expect(browserTabFor([tab('http://localhost:5173/login?next=%2Fsettings')], 'http://localhost:3000/settings')).toBeUndefined();
  expect(browserTabFor([tab('http://localhost:3000/login?next=%2Fsettings')], 'http://localhost:3000/settings')).toBeDefined();
  // The query and the fragment the question names are part of its page; what a sign-in adds is not.
  expect(browserTabFor([tab('https://video.example/watch?v=abc', true)], 'https://video.example/watch?v=def')).toBeUndefined();
  expect(browserTabFor([tab('https://app.example/#/home', true)], 'https://app.example/#/login')).toBeUndefined();
  const watch = tab('https://video.example/watch?v=def&t=12');
  expect(browserTabFor([watch], 'https://video.example/watch?v=def')).toBe(watch);
  expect(browserTabFor([tab('https://app.example/#/login')], 'https://app.example/')).toBeDefined();
  expect(browserTabFor([tab('https://other.example/login', true)], 'https://shop.example/login')).toBeUndefined();
  expect(browserTabFor([tab('https://shop.example/login')], 'not a url')).toBeUndefined();
});

test('only the owner or a paired device says a person opened or closed the tab', () => {
  expect(callerAction({ kind: 'close', manual: true }, 'agent')).toEqual({ kind: 'close' });
  expect(callerAction({ kind: 'open', url: 'https://a.example/', reuse: true, manual: true }, 'plugin')).toEqual({ kind: 'open', url: 'https://a.example/', reuse: true });
  expect(callerAction({ kind: 'close', manual: true }, 'owner')).toEqual({ kind: 'close', manual: true });
  expect(callerAction({ kind: 'close', manual: true }, 'session')).toEqual({ kind: 'close', manual: true });
  for (const bad of [null, undefined, 'close']) expect(callerAction(bad as never, 'agent')).toBe(bad as never);
});
