import { subscriptionProxyOf, type ProviderDescriptor, type SubscriptionProxy } from '@boite/contracts';
import type { Core } from '../core.ts';

export const PROXY_KEY_ENV = 'BOITE_SUBSCRIPTION_PROXY_KEY';
/** The proxy's address in an agent's environment, set only while a route sends it there. */
export const PROXY_URL_ENV = 'BOITE_SUBSCRIPTION_PROXY_URL';
/** Prefix of an OpenCode provider injected by the core. */
export const PROXY_PREFIX_ENV = 'BOITE_SUBSCRIPTION_PROXY_PREFIX';

export function activeSubscriptionProxy(core: Core, provider: ProviderDescriptor): SubscriptionProxy | null {
  return subscriptionProxyOf(core.settings.get(), provider, core.quotas?.gateway.state());
}

export function proxyApiUrl(proxy: SubscriptionProxy): string {
  return `${proxy.baseUrl.replace(/\/v1\/?$/, '').replace(/\/$/, '')}/v1`;
}

/**
 * The gateway as its turns reach it, one name per route: its API address as
 * the drivers use it (`proxyApiUrl`), the scheme and host in lower case, with
 * no credential, query or fragment. Two paths on one origin are two routes.
 */
export function proxyRouteOf(proxy: SubscriptionProxy): string {
  const api = proxyApiUrl(proxy);
  const match = /^([a-z][a-z0-9+.-]*:\/\/)(?:[^/?#@]*@)?([^/?#@]+)([^?#]*)/i.exec(api);
  return match ? `${match[1]}${match[2]}`.toLowerCase() + match[3] : api.replace(/^[^/?#@]*@|[?#].*$/g, '');
}
