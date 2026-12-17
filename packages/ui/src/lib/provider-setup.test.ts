import { describe, expect, test } from 'vitest';
import type { Account, ProviderSummary } from '@boite/contracts';
import { connected, freeOnly, setupStep } from './provider-setup';

function provider(extra: Partial<ProviderSummary> = {}): ProviderSummary {
  return {
    id: 'opencode-v2', name: 'OpenCode 2', shortName: 'OpenCode 2', protocol: 'acp', source: 'shipped', available: true,
    executable: '/usr/bin/opencode2', models: [], login: { kind: 'terminal' }, alwaysIsolated: false, install: null,
    capabilities: { approvals: true, hooks: true, checkpoint: false, images: true, planMode: true, resume: true },
    ...extra,
  };
}

function account(status: Account['status']): Account {
  return { id: `a-${status}`, providerId: 'opencode-v2', label: 'Default', isolationDir: null, status, identity: null, createdAt: 0 };
}

describe('an agent that runs free models with no login', () => {
  const free = provider({ signInOptional: true });
  const none = () => false;

  test('is ready and connected with no account signed in', () => {
    expect(setupStep(free, null, [account('unknown')], none)).toBe('ready');
    expect(connected(free, [account('unknown')])).toBe(true);
    expect(freeOnly(free, [account('unknown')])).toBe(true);
  });

  test('a signed-in account is no longer free only', () => {
    expect(freeOnly(free, [account('unknown'), account('ok')])).toBe(false);
    expect(setupStep(free, null, [account('ok')], none)).toBe('ready');
  });

  test('an account the agent refused still asks for a sign-in', () => {
    expect(setupStep(free, null, [account('unauthenticated')], none)).toBe('sign-in');
    expect(connected(free, [account('unauthenticated')])).toBe(false);
  });

  test('a provider that needs its login stays behind the sign-in', () => {
    const paid = provider({ id: 'pi', name: 'pi', protocol: 'pi' });
    expect(setupStep(paid, null, [{ ...account('unknown'), providerId: 'pi' }], none)).toBe('sign-in');
    expect(connected(paid, [{ ...account('unknown'), providerId: 'pi' }])).toBe(false);
  });

  test('missing or turned off, it is not ready', () => {
    expect(connected(provider({ signInOptional: true, available: false }), [account('unknown')])).toBe(false);
    expect(connected(provider({ signInOptional: true, enabled: false }), [account('unknown')])).toBe(false);
  });
});

describe('an agent that runs only through Douane', () => {
  const dsh = provider({ id: 'dsh', name: 'DeepSeek Harness', shortName: 'dsh', protocol: 'dsh', login: false, alwaysIsolated: true });
  const own = (status: Account['status']): Account => ({ ...account(status), providerId: 'dsh' });
  const none = () => false;

  test('asks for Douane, not for a sign-in or its own app, while the gateway is off', () => {
    expect(setupStep(dsh, null, [own('unauthenticated')], none)).toBe('gateway');
    expect(setupStep(dsh, null, [], none)).toBe('gateway');
    expect(connected(dsh, [own('unauthenticated')])).toBe(false);
  });

  test('is ready once Douane signs its account in', () => {
    expect(setupStep(dsh, null, [own('ok')], none)).toBe('ready');
    expect(connected(dsh, [own('ok')])).toBe(true);
  });
});
