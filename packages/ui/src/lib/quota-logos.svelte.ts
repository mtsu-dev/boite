import { untrack } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import type { GatewayLogo } from '@boite/contracts';
import type { Client } from './client';

/**
 * The logos a gateway gives its quota groups, by the version its rows name.
 * That version is made from the image, so one map serves every machine and
 * nothing in it goes stale.
 */
const logos = new SvelteMap<string, GatewayLogo | 'asked' | 'failed'>();

/** The logo, null while it is on its way, undefined when nobody asked for it or it did not come. */
export function quotaLogo(version: string | undefined): GatewayLogo | null | undefined {
  const known = version === undefined ? undefined : logos.get(version);
  if (known === 'asked') return null;
  return known === 'failed' ? undefined : known;
}

const isImage = (url: unknown): boolean => typeof url === 'string' && url.startsWith('data:image/');

/** Asks this core for the logos nothing here holds yet. One that failed is asked again with the next reading. */
export function askQuotaLogos(client: Client, versions: Iterable<string | undefined>): void {
  untrack(() => {
    for (const version of new Set(versions)) {
      const known = version === undefined ? null : logos.get(version);
      if (version === undefined || (known !== undefined && known !== 'failed')) continue;
      logos.set(version, 'asked');
      client.call('subscriptionProxy.logo', { version }).then(
        (logo) => { logos.set(version, isImage(logo?.dark) && (logo.light === undefined || isImage(logo.light)) ? logo : 'failed'); },
        () => { logos.set(version, 'failed'); }
      );
    }
  });
}
