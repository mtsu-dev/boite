import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { fill, strings } from '../lib/strings';
import SettingsPageHeader from './SettingsPageHeader.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

test('the scope line keeps the machine name in one piece, so it never breaks at its hyphen', () => {
  const scope = fill(strings.settings.scopeMachine, { machine: 'bsw-03' });
  mounted = mount(SettingsPageHeader, { target: document.body, props: { title: 'Voice', page: 'voice', scope, kind: 'machine', mobile: true } });
  flushSync();
  expect(document.querySelector('.machine-name')?.textContent).toBe('bsw-03');
  expect(document.querySelector('[data-testid=mobile-settings-page-scope]')?.textContent?.trim()).toBe(scope);
});
