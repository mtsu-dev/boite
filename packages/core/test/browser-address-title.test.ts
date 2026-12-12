import { expect, test } from 'bun:test';
import { namesAddress } from '../src/browser/page-events.ts';

test("Chrome's title for a document it names by its address is recognized, however much of it Chrome decoded", () => {
  // The reports Chromium sent for these addresses (browser-sharing.test.ts).
  expect(namesAddress('127.0.0.1:1/page-health', 'http://127.0.0.1:1/page-health')).toBe(true);
  expect(namesAddress('127.0.0.1:1/café bio 100%25', 'http://127.0.0.1:1/caf%C3%A9%20bio%20100%25')).toBe(true);
  expect(namesAddress('127.0.0.1:1/page-health?search=résumé C%3A%5CUsers', 'http://127.0.0.1:1/page-health?search=r%C3%A9sum%C3%A9%20C%3A%5CUsers')).toBe(true);
  expect(namesAddress('127.0.0.1:1', 'http://127.0.0.1:1/')).toBe(true);
  expect(namesAddress('https://example.com', 'https://example.com/')).toBe(true);
  expect(namesAddress('about:blank', 'about:blank')).toBe(true);
});

// A separator written out is not its escape: a backslash is read as a slash, and a colon before @ splits a name from a password.
for (const [title, url] of [
  ['127.0.0.1:1/a\\b', 'http://127.0.0.1:1/a%5Cb'],
  ['name:pass@127.0.0.1:1', 'http://name%3Apass@127.0.0.1:1/'],
  ['127.0.0.1:1/café bio 100%', 'http://127.0.0.1:1/caf%C3%A9%20bio%20100%25'],
  ['127.0.0.1:1/a/b', 'http://127.0.0.1:1/a%2Fb'],
  ['127.0.0.1:1/?a=1&b=2', 'http://127.0.0.1:1/?a=1%26b=2'],
  ['Restricted', 'http://127.0.0.1:1/page-health'],
] as const) {
  test(`${JSON.stringify(title)} does not name ${url}`, () => {
    expect(namesAddress(title, url)).toBe(false);
  });
}
