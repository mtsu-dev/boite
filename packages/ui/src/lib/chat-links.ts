import { escapeHtml, fileLinkHtml } from './file-links';

export { escapeHtml };

export type ChatLink = { kind: 'web' | 'file' | 'anchor' | 'email' | 'app'; target: string; line?: number };

/**
 * App links an answer may hand to the system beside the web and mail. Each is
 * pinned to a shape that carries an id and no launch arguments:
 * `steam://run/<id>//-arg` once passed options to a game. Keep this list and
 * the shell's opener scope (`apps/shell/src-tauri/capabilities/default.json`)
 * in step.
 */
const APP_LINKS = [/^steam:\/\/(?:run|rungameid|store|install)\/\d+\/?$/i];

export function appLink(target: string): boolean {
  return APP_LINKS.some((pattern) => pattern.test(target));
}

/** An `href` that leaves the app: the system browser, the mail client or a registered app. */
export function externalHref(href: string): boolean {
  return /^https?:\/\//i.test(href) || /^mailto:/i.test(href) || appLink(href);
}

/**
 * A bare local address with its port, `192.168.1.117:7337` or `localhost:3000/admin`:
 * a server to open in the browser, not `192.168.1.117` at line 7337. The port is
 * required, so a dotted version number is never taken for an address.
 */
const OCTET = String.raw`(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)`;
const HOST_PORT = new RegExp(String.raw`^(?:localhost|${OCTET}(?:\.${OCTET}){3}|\[[\da-f:.]+\]):\d{1,5}(?:[/?#][^\s]*)?$`, 'i');

/** Local links are handled by the owning core, never resolved against the UI's origin. */
export function chatLink(raw: string): ChatLink | null {
  let target = raw.trim();
  if (!target || /[\u0000-\u001f]/.test(target)) return null;
  if (HOST_PORT.test(target)) target = `http://${target}`;
  if (/^https?:\/\//i.test(target)) {
    try { return { kind: 'web', target: new URL(target).href }; } catch { return null; }
  }
  if (/^mailto:[^\s]+$/i.test(target)) return { kind: 'email', target };
  if (appLink(target)) return { kind: 'app', target };
  if (target.startsWith('#')) return { kind: 'anchor', target };
  if (/^file:\/\//i.test(target)) {
    try {
      const url = new URL(target);
      if (url.hostname && url.hostname !== 'localhost') return null;
      target = decodeURIComponent(url.pathname);
    } catch { return null; }
  } else {
    // Accept drive letters, reject executable and unknown URI schemes.
    if (/^[a-z][a-z\d+.-]*:/i.test(target) && !/^[a-z]:[\\/]/i.test(target)) return null;
    try { target = decodeURIComponent(target); } catch { return null; }
  }
  if (/[\u0000-\u001f]/.test(target) || /^[\\/]{2}/.test(target)) return null;
  // Markdown links can use the same leading slash as a Windows file URI.
  target = target.replaceAll('\\', '/').replace(/^\/([A-Za-z]:\/)/, '$1');
  const line = /(?::(\d+)(?::\d+)?|#L(\d+)(?:C\d+)?(?:-L?\d+)?)$/.exec(target);
  if (line) target = target.slice(0, line.index);
  return { kind: 'file', target, ...(line ? { line: Number(line[1] ?? line[2]) } : {}) };
}

/**
 * The path a file link names, whole, as it goes on the clipboard: a relative
 * one joined to the thread's folder, `.` and `..` resolved, written with
 * Windows separators when it is a Windows path, since `chatLink` turned them
 * all into `/`.
 */
export function fullPath(path: string, cwd: string | null | undefined): string {
  const inFolder = !cwd || /^(?:[a-z]:)?[\\/]/i.test(path) ? null : `${cwd}/${path}`;
  const whole = (inFolder ?? path).replaceAll('\\', '/');
  // The root stays whole: a share's `//server/share`, a drive's `C:/` or `/`. Nothing climbs above it.
  const root = /^\/\/[^/]+\/[^/]+\/?|^[a-z]:\/?|^\//i.exec(whole)?.[0] ?? '';
  const parts: string[] = [];
  for (const part of whole.slice(root.length).split('/')) {
    if (part === '' || part === '.') continue;
    if (part === '..' && parts.length > 0 && parts.at(-1) !== '..') parts.pop();
    else if (part !== '..' || !root) parts.push(part);
  }
  const base = root && !root.endsWith('/') ? `${root}/` : root;
  const joined = base + parts.join('/') + (parts.length > 0 && whole.endsWith('/') ? '/' : '') || '.';
  // An absolute POSIX path keeps its `/` even beside a Windows folder; only a path joined to that folder takes its `\\`.
  return /^(?:\/\/|[a-z]:\/)/i.test(joined) || (inFolder !== null && cwd!.includes('\\')) ? joined.replaceAll('/', '\\') : joined;
}

// Ratios and dates can have path separators without naming a file.
const NUMERIC_PATH = /^[\\/]?\d[\d.,\\/]*$/;

export function fileLike(text: string): boolean {
  if (NUMERIC_PATH.test(text)) return false;
  // Not a file, but `chatLink` makes it a web link, so a code span is still linked.
  if (HOST_PORT.test(text)) return true;
  return /^(?:\.{0,2}[\\/]|[a-z]:[\\/]|file:\/\/)/i.test(text) || /^[\w@.-]+[\\/][^\s]+$/.test(text) || /^[\w.-]+\.[a-z\d]{1,8}(?::\d+)?$/i.test(text);
}

/**
 * A thread as `boite threads` names it: `thr_x`, `<machine>/thr_x` or
 * `<core-id>/thr_x`.
 */
const THREAD_ID = 'thr_[0-9a-z]{12,32}';
/** A thread's id where no path goes on after it (`thr_x.ts`, `src\\thr_x`). */
const THREAD_END = String.raw`${THREAD_ID}(?![\w/\\-]|\.\w)`;
const THREAD_ADDRESS = new RegExp(String.raw`^(?:([\w.-]+)\/)?(${THREAD_ID})$`);

export function threadAddress(text: string): { where: string | null; threadId: string } | null {
  const match = THREAD_ADDRESS.exec(text);
  return match ? { where: match[1] ?? null, threadId: match[2]! } : null;
}

export function threadLinkHtml(label: string, address: string): string {
  return `<a href="#thread" data-thread-address="${escapeHtml(address)}">${escapeHtml(label)}</a>`;
}

/** A code span's link: a thread first, since `machine/thr_x` also reads as a relative path. */
export function codeLinkHtml(value: string): string | null {
  if (threadAddress(value)) return threadLinkHtml(value, value);
  return fileLike(value) ? linkHtml(value, value) : null;
}

export function linkHtml(label: string, raw: string): string {
  if (threadAddress(raw)) return threadLinkHtml(label, raw);
  const link = chatLink(raw);
  if (!link) return escapeHtml(label);
  const title = escapeHtml(label);
  if (link.kind === 'file') return fileLinkHtml(label, raw, link.target, link.line);
  return `<a href="${escapeHtml(link.target)}"${link.kind === 'web' ? ' target="_blank" rel="noopener noreferrer"' : ''}>${title}</a>`;
}

const SPACE = /\s/;

/** `\s` for one UTF-16 unit, without a regex for ASCII. */
function isSpace(code: number): boolean {
  return code === 32 || (code >= 9 && code <= 13) || (code > 127 && SPACE.test(String.fromCharCode(code)));
}

const LABEL_STOP = (code: number) => code === 93 || code === 10; // ] \n
const WORD_STOP = (code: number) => !isSpace(code);
const ANGLE_STOP = (code: number) => code === 62 || code === 10; // > \n
const WEB_RUN_STOP = (code: number) => code === 41 || isSpace(code); // )
const RUN_STOP = (code: number) => code === 40 || code === 41 || isSpace(code); // ( )
const GROUP_STOP = (code: number) => code === 40 || code === 41;
const AUTO_STOP = (code: number) => code === 62 || isSpace(code); // >
const PATH_STOP = (code: number) => code === 60 || code === 62 || isSpace(code); // < >
const WHERE_STOP = (code: number) => code === 64 || !isNameChar(code); // @

/** `[\w@.-]` for one UTF-16 unit. */
function isNameChar(code: number): boolean {
  return (code >= 97 && code <= 122) || (code >= 64 && code <= 90) || (code >= 48 && code <= 57) || code === 95 || code === 46 || code === 45;
}

function isSeparator(code: number): boolean {
  return code === 47 || code === 92;
}

/**
 * The first index at or after a position whose character `stop` accepts, the
 * text's length when none does. It remembers its last search, so a search that
 * starts inside the stretch already read costs nothing.
 */
class Forward {
  #from = -1;
  #at = 0;

  constructor(private readonly text: string, private readonly stop: (code: number) => boolean) {}

  find(from: number): number {
    if (this.#from >= 0 && from >= this.#from && from <= this.#at) return this.#at;
    let at = from;
    while (at < this.text.length && !this.stop(this.text.charCodeAt(at))) at += 1;
    this.#from = from;
    this.#at = at;
    return at;
  }
}

type BracketLink = { index: number; end: number; label: string; target: string; angle: boolean };

/**
 * The `[label](destination)` links of a text, read in linear time. A regex
 * retries from every `[` and reads to the end of the label each time, so a
 * line of 32,000 `[` took seconds. Every `[` before a label's `]` shares that
 * `]` and what follows it, so when one fails they all do and the scan jumps to
 * the `]`. `web` reads the plain renderer's links, `[label](http://...)` only;
 * otherwise a destination is `<...>` or a run of characters and balanced
 * parentheses, and a `!` before the `[` belongs to the link, as
 * `!?\[([^\]\n]+)\]\(\s*(?:<([^>\n]+)>|((?:[^\s()]|\([^()]*\))+))\s*\)` reads.
 */
class BracketLinks {
  readonly #label: Forward;
  readonly #word: Forward;
  readonly #angle: Forward;
  readonly #run: Forward;
  readonly #group: Forward;
  #from = -1;
  #found: BracketLink | null = null;

  constructor(private readonly text: string, private readonly web: boolean) {
    this.#label = new Forward(text, LABEL_STOP);
    this.#word = new Forward(text, WORD_STOP);
    this.#angle = new Forward(text, ANGLE_STOP);
    this.#run = new Forward(text, web ? WEB_RUN_STOP : RUN_STOP);
    this.#group = new Forward(text, GROUP_STOP);
  }

  /** The first link that starts at or after `at`, null when none does. */
  next(at: number): BracketLink | null {
    // No link starts between the last search and what it found, so that answer holds from here too.
    if (this.#from >= 0 && at >= this.#from && (this.#found === null || this.#found.index >= at)) return this.#found;
    this.#from = at;
    this.#found = this.#scan(at);
    return this.#found;
  }

  #scan(at: number): BracketLink | null {
    const text = this.text;
    for (let open = text.indexOf('[', at); open !== -1;) {
      const close = this.#label.find(open + 1);
      // No `]` or newline left: no `[` after this one closes either.
      if (close === text.length) return null;
      if (text[close] === ']' && close > open + 1 && text[close + 1] === '(') {
        const target = this.web ? this.#webTarget(close + 2) : this.#target(close + 2);
        if (target) {
          const index = !this.web && open > at && text[open - 1] === '!' ? open - 1 : open;
          return { index, label: text.slice(open + 1, close), ...target };
        }
      }
      open = text.indexOf('[', close + 1);
    }
    return null;
  }

  /** `https?:\/\/[^)\s]+\)` at `at`. */
  #webTarget(at: number): Omit<BracketLink, 'index' | 'label'> | null {
    const scheme = this.text.startsWith('https://', at) ? 8 : this.text.startsWith('http://', at) ? 7 : 0;
    if (scheme === 0) return null;
    const stop = this.#run.find(at + scheme);
    if (stop === at + scheme || this.text[stop] !== ')') return null;
    return { end: stop + 1, target: this.text.slice(at, stop), angle: false };
  }

  /** `\s*(?:<([^>\n]+)>|((?:[^\s()]|\([^()]*\))+))\s*\)` at `at`: the regex backtracks into neither part. */
  #target(at: number): Omit<BracketLink, 'index' | 'label'> | null {
    const text = this.text;
    const start = this.#word.find(at);
    if (text[start] === '<') {
      const close = this.#angle.find(start + 1);
      const end = text[close] === '>' && close > start + 1 ? this.#closing(close + 1) : -1;
      if (end >= 0) return { end, target: text.slice(start + 1, close), angle: true };
    }
    let stop = start;
    for (;;) {
      stop = this.#run.find(stop);
      if (text[stop] !== '(') break;
      const close = this.#group.find(stop + 1);
      if (text[close] !== ')') break;
      stop = close + 1;
    }
    const end = stop === start ? -1 : this.#closing(stop);
    return end < 0 ? null : { end, target: text.slice(start, stop), angle: false };
  }

  /** Past `\s*\)` at `at`, -1 when the next word is not `)`. */
  #closing(at: number): number {
    const close = this.#word.find(at);
    return this.text[close] === ')' ? close + 1 : -1;
  }
}

export type LinkToken = { index: number; text: string; label?: string; target?: string; auto?: string; thread?: boolean };

/**
 * Where a relative path ends, as `(?:[\w@.-]+[\\/])+[\w@.-]+\.[\w.-]+(?::\d+)?`
 * reads. That regex reads to the end of the stretch of names and separators from
 * every character of it, so 80 KB of `a/a/a` took seconds. Every start in one
 * stretch shares its last name with an extension, so the stretch is read once.
 */
class RelativePaths {
  #from = 0;
  #stop = 0;
  /** Where the stretch's last name with an extension starts, and where the path that holds it ends. */
  #name = -1;
  #end = -1;

  constructor(private readonly text: string) {}

  /** The end of the path that starts at the name character `at`, -1 when none does. */
  end(at: number): number {
    if (at < this.#from || at >= this.#stop) this.#read(at);
    return at < this.#name ? this.#end : -1;
  }

  #read(at: number): void {
    const text = this.text;
    this.#from = at;
    this.#name = -1;
    for (let start = at; ;) {
      let stop = start;
      while (stop < text.length && isNameChar(text.charCodeAt(stop))) stop += 1;
      this.#stop = stop;
      if (start > at) this.#extension(start, stop);
      if (stop === start || stop === text.length || !isSeparator(text.charCodeAt(stop))) return;
      start = stop + 1;
    }
  }

  /** Keeps the name `[start, stop)` when it has an extension: its last `.` past the first character with `[\w.-]` after it. */
  #extension(start: number, stop: number): void {
    const text = this.text;
    let dot = stop - 2;
    while (dot > start && !(text[dot] === '.' && text[dot + 1] !== '@')) dot -= 1;
    if (dot <= start) return;
    const at = text.slice(dot, stop).indexOf('@');
    let end = at < 0 ? stop : dot + at;
    if (end === stop && text[end] === ':') {
      let line = end + 1;
      while (text.charCodeAt(line) >= 48 && text.charCodeAt(line) <= 57) line += 1;
      if (line > end + 1) end = line;
    }
    this.#name = start;
    this.#end = end;
  }
}

/**
 * The tokens other than `[label](destination)`, read forward in linear time. At
 * each position, in this order: an autolink `<https://...>`, a bare address, a
 * relative path, a thread, an absolute path. The thread comes before the
 * absolute path, which would otherwise take `/thr_x` out of `machine/thr_x`.
 */
class OtherTokens {
  readonly #auto: Forward;
  readonly #path: Forward;
  readonly #where: Forward;
  readonly #relative: RelativePaths;
  readonly #autoScheme = /<(?:https?:\/\/|mailto:|steam:\/\/)/y;
  readonly #scheme = /(?:https?|steam):\/\//y;
  readonly #thread = new RegExp(THREAD_END, 'y');

  constructor(private readonly text: string) {
    this.#auto = new Forward(text, AUTO_STOP);
    this.#path = new Forward(text, PATH_STOP);
    this.#where = new Forward(text, WHERE_STOP);
    this.#relative = new RelativePaths(text);
  }

  /** The first token that starts at or after `from`, null when none does. */
  next(from: number): LinkToken | null {
    for (let at = from; at < this.text.length; at += 1) {
      const code = this.text.charCodeAt(at);
      const token = code === 60 ? this.#autolink(at) : code === 47 || isNameChar(code) ? this.#at(at, code) : null;
      if (token) return token;
    }
    return null;
  }

  #token(at: number, end: number): LinkToken {
    return { index: at, text: this.text.slice(at, end) };
  }

  /** Where `pattern` ends at `at`, -1 when it does not match there. */
  #after(pattern: RegExp, at: number): number {
    pattern.lastIndex = at;
    return pattern.test(this.text) ? pattern.lastIndex : -1;
  }

  #autolink(at: number): LinkToken | null {
    const start = this.#after(this.#autoScheme, at);
    if (start < 0) return null;
    const end = this.#auto.find(start);
    return end > start && this.text[end] === '>' ? { ...this.#token(at, end + 1), auto: this.text.slice(at + 1, end) } : null;
  }

  #at(at: number, code: number): LinkToken | null {
    if (code === 104 || code === 115) { // h s
      const start = this.#after(this.#scheme, at);
      const end = start < 0 ? -1 : this.#path.find(start);
      if (end > start) return this.#token(at, end);
    }
    const before = at === 0 ? '' : this.text[at - 1]!;
    if (code !== 47) {
      const relative = this.#relative.end(at);
      // A relative path does not follow a word character or a colon; an absolute one may start there.
      if (relative >= 0 && !/[\w:]/.test(before)) return this.#token(at, relative);
      if (relative >= 0) {
        const absolute = this.#absolute(at, code);
        return absolute < 0 ? null : this.#token(at, absolute);
      }
      const thread = this.#threadEnd(at);
      if (thread >= 0) return /[\w:/\\.-]/.test(before) ? null : { ...this.#token(at, thread), thread: true };
    }
    // An absolute path starts a word: `image/png`, `cwd/project` and `` `a`/`b` `` name no root.
    const absolute = this.#absolute(at, code);
    return absolute < 0 || /[\w`.)\]}-]/.test(before) ? null : this.#token(at, absolute);
  }

  /** The end of `<machine>/thr_x` or `thr_x` at `at`, -1 when neither is there. */
  #threadEnd(at: number): number {
    const where = this.#where.find(at);
    const named = where > at && this.text[where] === '/' ? this.#after(this.#thread, where + 1) : -1;
    return named >= 0 ? named : this.#after(this.#thread, at);
  }

  /** The end of `(?:[A-Za-z]:[\\/]|\.\.?[\\/]|\/)[^\s<>]+` at `at`, -1 when it does not match. */
  #absolute(at: number, code: number): number {
    const text = this.text;
    let start = at + 1;
    if (code === 46) { // .
      if (text[start] === '.') start += 1;
      if (!isSeparator(text.charCodeAt(start))) return -1;
      start += 1;
    } else if (code !== 47) {
      if (text[start] !== ':' || !isSeparator(text.charCodeAt(start + 1)) || !/[A-Za-z]/.test(text[at]!)) return -1;
      start += 2;
    }
    const end = this.#path.find(start);
    return end > start ? end : -1;
  }
}

/**
 * The link tokens of `text`, in order: the leftmost of the next bracket link
 * and the next other token. They never start on the same character: a bracket
 * link starts on `[` or `!`, no other token does.
 */
export function* linkTokens(text: string): Generator<LinkToken> {
  // Every bracket link holds `](`: a text without one never builds the scanner.
  const links = text.includes('](') ? new BracketLinks(text, false) : null;
  const others = new OtherTokens(text);
  // The next other token from where the last search started: it holds while it lies ahead.
  let other: LinkToken | null | undefined;
  for (let at = 0; ;) {
    if (other === undefined || (other !== null && other.index < at)) other = others.next(at);
    const link = links?.next(at) ?? null;
    const token: LinkToken | null = link && (!other || link.index < other.index)
      ? { index: link.index, text: text.slice(link.index, link.end), label: link.label, target: link.target }
      : other;
    if (!token) return;
    at = token.index + token.text.length;
    // A numeric denominator can end on markdown delimiters, not just punctuation.
    if (token.text.startsWith('/') && /\d/.test(text[token.index - 1] ?? '')) continue;
    yield token;
  }
}

/** Tokenize links before emphasis, keeping URL punctuation and escaped attributes intact. */
export function richInline(text: string, format: (text: string) => string, explicit = true): string {
  let out = '', start = 0;
  for (const token of linkTokens(text)) {
    // A Markdown parser already rejected this link; do not retry its decoded destination.
    if (!explicit && token.label !== undefined) {
      out += format(text.slice(start, token.index)) + escapeHtml(token.text);
      start = token.index + token.text.length;
      continue;
    }
    if (token.thread) {
      out += format(text.slice(start, token.index)) + threadLinkHtml(token.text, token.text);
      start = token.index + token.text.length;
      continue;
    }
    let raw = token.target ?? token.auto ?? token.text;
    let suffix = '';
    if (token.label === undefined && token.auto === undefined) {
      let end = raw.length;
      while (end > 0 && '.,;!?'.includes(raw[end - 1]!)) end -= 1;
      // A `)` that closes nothing in the address belongs to the sentence.
      let unopened = 0;
      for (let i = 0; i < end; i += 1) unopened += raw[i] === ')' ? 1 : raw[i] === '(' ? -1 : 0;
      for (; unopened > 0 && raw[end - 1] === ')'; unopened -= 1) end -= 1;
      suffix = raw.slice(end); raw = raw.slice(0, end);
    }
    if (token.label === undefined && token.auto === undefined && NUMERIC_PATH.test(raw)) continue;
    out += format(text.slice(start, token.index));
    out += linkHtml(token.label ?? raw, raw) + escapeHtml(suffix);
    start = token.index + token.text.length;
  }
  return out + format(text.slice(start));
}
