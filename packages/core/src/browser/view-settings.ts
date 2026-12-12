import { renderScale } from './chromium.ts';
import type { Tab } from './types.ts';

/**
 * The caller runs a viewport change in a screen turn so a capture cannot undo it.
 * `sizing` says where the size comes from: a viewer's fit is remembered as the
 * size the agent's `reset-viewport` gives the page back. `follow`: a view's own
 * follow, which leaves a page pinned by the time its turn comes as it is, since
 * resizes take turns in the order they were asked.
 */
export async function setViewport(tab: Tab, size: Tab['viewport'], sizing: Tab['sizing'], follow = false): Promise<void> {
  if (follow && tab.sizing === 'pinned') return;
  if (size) await tab.page.send('Emulation.setDeviceMetricsOverride', { ...size, deviceScaleFactor: renderScale(), mobile: false });
  else await tab.page.send('Emulation.clearDeviceMetricsOverride');
  tab.viewport = size;
  tab.sizing = sizing;
  if (sizing === 'fit') tab.fitted = size;
}

/**
 * What the agent's `reset-viewport` gives the page back to: free, at the size a
 * viewer last fitted it to, else the browser window's. Its viewers then fit it
 * to their panels again.
 */
export function givenBack(tab: Tab): [size: Tab['viewport'], sizing: Tab['sizing']] {
  return [tab.fitted, 'free'];
}

export async function setAppearance(tab: Tab, colorScheme: Tab['colorScheme']): Promise<void> {
  await tab.page.send('Emulation.setEmulatedMedia', { features: colorScheme === 'system' ? [] : [{ name: 'prefers-color-scheme', value: colorScheme }] });
  tab.colorScheme = colorScheme;
}
