import { expect } from 'bun:test';
import { createBrowserFixture } from './browser/fixture.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real } = browserFixture;

/** Chrome refuses port 1 (`ERR_UNSAFE_PORT`) and commits its own error page there. */
const FAILED = 'http://127.0.0.1:1/';

real("a page the owner opens that fails keeps its address through Chrome's error page and a profile change", async () => {
  const { owner, agent, threadId } = browserFixture;
  await owner.call('threads.subscribe', { threadId });
  const tabs = async () => (await owner.call('browser.remoteStatus', { threadId })).tabs;
  // The panel's own open lands on the error page, which says why, instead of failing.
  const opened = await owner.call('browser.command', { threadId, action: { kind: 'open', url: FAILED, manual: true } });
  expect(opened.tabId).toBeString();
  const tabId = opened.tabId!;
  // Chrome names the page it committed by its internal address: the tab never does.
  const page = async () => String(await agent.call('browser.command', { threadId, tabId, action: { kind: 'evaluate', expression: 'location.href' } }).then(reply => reply.value, () => ''));
  for (let i = 0; i < 50 && !(await page()).startsWith('chrome-error:'); i++) await Bun.sleep(100);
  await Bun.sleep(300);
  expect(await tabs()).toEqual([expect.objectContaining({ tabId, url: FAILED })]);
  // A viewer's address bar shows the same address, never the error document's.
  const frame = await owner.call('browser.remoteFrame', { threadId, tabId });
  expect('url' in frame ? frame.url : '').toBe(FAILED);
  // Another profile reloads the same address in the same tab.
  await owner.call('browser.command', { threadId, tabId, action: { kind: 'profile-switch', profile: 'private' } });
  await Bun.sleep(300);
  expect(await tabs()).toEqual([expect.objectContaining({ url: FAILED, profile: 'private' })]);
  // An agent still hears that its page could not be opened.
  expect(await thrown(agent.call('browser.command', { threadId, action: { kind: 'navigate', url: FAILED } }))).toThrow('ERR_UNSAFE_PORT');
}, 60_000);
