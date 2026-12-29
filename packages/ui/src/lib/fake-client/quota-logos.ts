/** The logos the fake Douane gives its quota groups: a version on the group, the image on `subscriptionProxy.logo`. */
import { RpcErrorCode, type GatewayLogo } from '@boite/contracts';
import { RpcFailure } from '../client';
import { providerLogos } from '../provider-logos';
import type { FakeMethods } from './context';

const url = (svg: string) => `data:image/svg+xml;base64,${btoa(svg)}`;

/** A 24 px drawing in one colour, and in another on a light theme. */
function drawing(path: string, dark: string, light: string): GatewayLogo {
  const svg = (fill: string) => url(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="${fill}" fill-rule="evenodd" d="${path}"/></svg>`);
  return { dark: svg(dark), light: svg(light) };
}

/** The mark of an agent, as the image a gateway would send. */
function agentMark(id: string): GatewayLogo {
  const mark = providerLogos[id];
  if (mark?.kind !== 'paths') throw new Error(`the fake Douane has no drawing of ${id}`);
  const svg = (theme: 'dark' | 'light') => url(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="${mark.viewBox}">` +
    mark.paths.map((path) => `<path fill="${typeof path.fill === 'string' ? path.fill : path.fill[theme]}" d="${path.d}"/>`).join('') + '</svg>');
  const [dark, light] = [svg('dark'), svg('light')];
  return light === dark ? { dark } : { dark, light };
}

/** By quota group. Antigravity has none, as from a gateway that gives no logo: its agent's own mark stands in. */
const logos: Record<string, GatewayLogo> = {
  claude: agentMark('claude'),
  codex: agentMark('codex'),
  meta: agentMark('muse'),
  'mistral-studio': agentMark('vibe'),
  // LobeHub's `openrouter.svg` and `fireworks.svg` (MIT).
  openrouter: drawing('M18.654 3.87a5.087 5.087 0 110 10.174L23.7 19.09c.64.641.187 1.737-.72 1.737H8.48a8.479 8.479 0 010-16.958h10.175zM8.479 7.26a5.087 5.087 0 100 10.176 5.087 5.087 0 000-10.175z', '#ffffff', '#000000'),
  nexus: drawing('M14.8 5l-2.801 6.795L9.195 5H7.397l3.072 7.428a1.64 1.64 0 003.038.002L16.598 5H14.8zm1.196 10.352l5.124-5.244-.699-1.669-5.596 5.739a1.664 1.664 0 00-.343 1.807 1.642 1.642 0 001.516 1.012L16 17l8-.02-.699-1.669-7.303.041h-.002zM2.88 10.104l.699-1.669 5.596 5.739c.468.479.603 1.189.343 1.807a1.643 1.643 0 01-1.516 1.012l-8-.018-.002.002.699-1.669 7.303.042-5.122-5.246z', '#ffffff', '#5019c5')
};

const versionOf = (group: string) => `fake-logo-${group}`;

/** What the core adds to a group of `subscriptionProxy.quotas`: nothing when the gateway gave no logo. */
export const groupLogo = (group: string): { logo?: string } => (logos[group] ? { logo: versionOf(group) } : {});

export const quotaLogoMethods = {
  'subscriptionProxy.logo': async (params) => {
    const logo = Object.entries(logos).find(([group]) => versionOf(group) === params.version)?.[1];
    if (!logo) {
      throw new RpcFailure({
        code: RpcErrorCode.Refused,
        message: 'subscriptionProxy.logo: the gateway gives none of its quotas this logo now; read subscriptionProxy.quotas again',
        data: { field: 'version', version: params.version, expected: 'a logo that subscriptionProxy.quotas names' }
      });
    }
    return { ...logo };
  }
} satisfies Partial<FakeMethods>;
