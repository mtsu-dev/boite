import { desktopShell } from './shell-platform';
/**
 * What this client says it runs on (`hello` `client.device`), so an agent
 * knows where a prompt came from. The shell names the computer with the name
 * its own core reported: a remote core cannot see it. Until that core has
 * said hello the shell says nothing, and the core on this machine fills in
 * its own name. The web app says `phone` on a touch screen, `browser` otherwise.
 */
let computer: string | null = null;

/** The shell's own core answered hello: its hostname is this computer's. */
export function noteThisComputer(hostname: string | undefined): void {
  if (hostname) computer = hostname;
}

/**
 * The primary pointer is coarse: the question the app's touch rules ask.
 * Such a device usually types on a touch keyboard, which has no Shift+Enter,
 * so the composer's Enter writes a new line there. An engine with no `matchMedia` is not one, so the composer keeps
 * Enter's send. `hasKeyboard` in `live-input.ts` asks this same question but
 * deliberately defaults the other way there, keeping the live view's
 * on-screen controls.
 */
export function touchScreen(): boolean {
  return typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches;
}

export function deviceLabel(): string | null {
  if (desktopShell()) return computer;
  return touchScreen() || /Android|iPhone|iPad|iPod|Mobile/i.test(navigator.userAgent) ? 'phone' : 'browser';
}

/**
 * The name this device joins a group under, which its list shows on every
 * member: its system and its browser (`Android · Chrome`), so two phones read
 * apart. Proper names in every language. The shell keeps its computer's name;
 * an agent string that names neither falls back to `phone` or `browser`.
 */
export function deviceName(): string | null {
  if (desktopShell()) return computer;
  return systemAndBrowser(navigator.userAgent, navigator.maxTouchPoints ?? 0) ?? deviceLabel();
}

/** `iPad · Safari` from a browser's agent string; an iPad asks for desktop pages as a Mac, which has no touch screen. */
export function systemAndBrowser(agent: string, touchPoints: number): string | null {
  const system = /iPhone|iPod/.test(agent) ? 'iPhone' : /iPad/.test(agent) || (/Macintosh/.test(agent) && touchPoints > 1) ? 'iPad'
    : /Android/.test(agent) ? 'Android' : /CrOS/.test(agent) ? 'ChromeOS' : /Windows/.test(agent) ? 'Windows'
    : /Macintosh|Mac OS X/.test(agent) ? 'macOS' : /Linux/.test(agent) ? 'Linux' : null;
  // The ones built on another's engine say so after its token: they are tested first.
  const browser = /\bEdg(e|A|iOS)?\//.test(agent) ? 'Edge' : /\b(OPR|OPiOS)\//.test(agent) ? 'Opera' : /\bSamsungBrowser\//.test(agent) ? 'Samsung Internet'
    : /\b(Firefox|FxiOS)\//.test(agent) ? 'Firefox' : /\b(?:Headless)?(Chrome|CriOS|Chromium)\//.test(agent) ? 'Chrome' : /\bSafari\//.test(agent) ? 'Safari' : null;
  return system && browser ? `${system} · ${browser}` : system ?? browser;
}
