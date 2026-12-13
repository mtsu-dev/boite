import { expect, test } from 'vitest';
import { systemAndBrowser } from './device';

test('a paired device is named after its system and its browser, so two phones read apart', () => {
  const named = (agent: string, touchPoints = 0) => systemAndBrowser(agent, touchPoints);
  expect(named('Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36')).toBe('Android · Chrome');
  expect(named('Mozilla/5.0 (Linux; Android 14; SM-S921B) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/26.0 Chrome/122.0.0.0 Mobile Safari/537.36')).toBe('Android · Samsung Internet');
  expect(named('Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1')).toBe('iPhone · Safari');
  expect(named('Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/131.0.6778.73 Mobile/15E148 Safari/604.1')).toBe('iPhone · Chrome');
  // An iPad asks for desktop pages as a Mac: its touch screen tells it apart.
  const desktopSafari = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15';
  expect(named(desktopSafari, 5)).toBe('iPad · Safari');
  expect(named(desktopSafari)).toBe('macOS · Safari');
  expect(named('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0')).toBe('Windows · Edge');
  expect(named('Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0')).toBe('Linux · Firefox');
  expect(named('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 OPR/115.0.0.0')).toBe('Linux · Opera');
  // A headless Chrome (an automated check) is Chrome too, not the Safari its agent string also names.
  expect(named('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/131.0.0.0 Safari/537.36')).toBe('Linux · Chrome');
  // Neither named: the caller falls back to phone or browser, which the list translates.
  expect(named('curl/8.5.0')).toBeNull();
});
