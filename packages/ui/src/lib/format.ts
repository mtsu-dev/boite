import { fill, formatLocale, strings } from './i18n.svelte';
import { whenIdle } from './idle';

/*
 * Numbers, sizes and clocks, in the language the app is speaking.
 *
 * `Intl` objects are not free to build, and these are called once per row of
 * every list, so each is built when it is first read and kept. All of them at
 * once held the page for 100 ms under a person's first message. The tag comes
 * from `formatLocale()`: changing the language begins a second set and every
 * row drawn after that reads the new one.
 */
interface Formatters {
  clock: Intl.DateTimeFormat;
  dayClock: Intl.DateTimeFormat;
  calendar: Intl.DateTimeFormat;
  longDay: Intl.DateTimeFormat;
  counter: Intl.NumberFormat;
  plain: Intl.NumberFormat;
  /** One digit after the decimal sign, always: `38.0 s`, `38,0 s`. */
  tenths: Intl.NumberFormat;
  whole: Intl.NumberFormat;
  credits: Intl.NumberFormat;
  /** A share with the language's own percent sign and spacing: `19%`, `19 %`. */
  share: Intl.NumberFormat;
  weekday: Intl.DateTimeFormat;
  quotaDay: Intl.DateTimeFormat;
  quotaYear: Intl.DateTimeFormat;
  /** What `Date.toLocaleString(tag)` writes, built once rather than on every call. */
  exact: Intl.DateTimeFormat;
  /** The day spelled out and the time to the second: a message's hover title. */
  full: Intl.DateTimeFormat;
}

const sets = new Map<string, Formatters>();

/**
 * French groups thousands with a narrow no-break space, a character none of the
 * bundled faces draws: each run fell back to a system face its own way, and
 * "1 700" lost its gap beside a "2 000" that kept it. The plain no-break space
 * every face has groups them alike and never breaks the number.
 */
class Grouped extends Intl.NumberFormat {
  override format(value: number | bigint): string { return super.format(value).replaceAll('\u202f', '\u00a0'); }
}

function whenRead<T extends object>(makers: { [Name in keyof T]: () => T[Name] }): T {
  const made = {} as T;
  for (const name of Object.keys(makers) as (keyof T)[]) {
    const get = (): T[keyof T] => {
      const value = makers[name]();
      Object.defineProperty(made, name, { value });
      return value;
    };
    Object.defineProperty(made, name, { get, configurable: true });
  }
  return made;
}

function formatters(): Formatters {
  const tag = formatLocale();
  const known = sets.get(tag);
  if (known) return known;
  const date = (options: Intl.DateTimeFormatOptions) => () => new Intl.DateTimeFormat(tag, options);
  const number = (options: Intl.NumberFormatOptions = {}) => () => new Grouped(tag, options);
  const made = whenRead<Formatters>({
    clock: date({ hour: '2-digit', minute: '2-digit', second: '2-digit' }),
    dayClock: date({ hour: '2-digit', minute: '2-digit' }),
    calendar: date({ day: 'numeric', month: 'short' }),
    longDay: date({ weekday: 'long', day: 'numeric', month: 'long' }),
    counter: number({ notation: 'compact', maximumFractionDigits: 1 }),
    plain: number(),
    tenths: number({ minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    whole: number({ maximumFractionDigits: 0 }),
    credits: number({ maximumSignificantDigits: 6 }),
    share: number({ style: 'percent', maximumFractionDigits: 1 }),
    weekday: date({ weekday: 'short', hour: '2-digit', minute: '2-digit' }),
    quotaDay: date({ weekday: 'long' }),
    quotaYear: date({ year: 'numeric', month: 'short', day: 'numeric' }),
    exact: date({ year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' }),
    full: date({ dateStyle: 'full', timeStyle: 'medium' })
  });
  sets.set(tag, made);
  return made;
}

export function bytes(value: number | null | undefined): string {
  const units = strings.units;
  if (value === null || value === undefined) return strings.common.none;
  const { whole } = formatters();
  if (value < 1024) return `${value} ${units.bytes}`;
  if (value < 1024 * 1024) return `${whole.format(value / 1024)} ${units.kilobytes}`;
  if (value < 1024 * 1024 * 1024) return `${whole.format(value / (1024 * 1024))} ${units.megabytes}`;
  return gigabytes(value);
}

/** Keep comparable limits in one unit even below a gigabyte. */
export function gigabytes(bytes: number): string {
  const value = bytes / (1024 * 1024 * 1024);
  const { tenths } = formatters();
  const amount = value > 0 && value < 0.05 ? `<${tenths.format(0.1)}` : tenths.format(value);
  return `${amount} ${strings.units.gigabytes}`;
}

/**
 * A size being downloaded, read against another: whole kilobytes under a
 * megabyte, then megabytes to one decimal, so "1.2 MB / 3.4 MB" moves while
 * it loads instead of sitting on "1 MB / 3 MB".
 */
export function transferBytes(value: number): string {
  const units = strings.units;
  const { tenths, whole } = formatters();
  if (value < 1024 * 1024) return `${whole.format(Math.ceil(value / 1024))} ${units.kilobytes}`;
  return `${tenths.format(value / (1024 * 1024))} ${units.megabytes}`;
}

/**
 * A measured span: milliseconds under a second, where a process or a call is
 * told apart by them, then the one duration style the app uses (`elapsed`).
 */
export function millis(value: number | null | undefined): string {
  if (value === null || value === undefined) return strings.common.none;
  if (value < 1000) return `${Math.round(value)} ${strings.units.milliseconds}`;
  return elapsed(value);
}

/** An effort or speed level in the app's language, by the id providers share; another id keeps the provider's word. */
export function levelName(level: { id: string; label: string }): string {
  const name: unknown = (strings.effortLevels as unknown as Record<string, unknown>)[level.id];
  return typeof name === 'string' ? name : level.label;
}

/** A model's effort level `id` in the app's language; an id the model does not list stays as it is. */
export function effortName(model: { effort?: { levels: readonly { id: string; label: string }[] } | null } | null | undefined, id: string): string {
  const level = model?.effort?.levels.find((entry) => entry.id === id);
  return level ? levelName(level) : id;
}

/**
 * A quota window the core named in English (`5 hours`, `Weekly`, `Monthly`,
 * `Credits`) in the app's language; any other name as sent. The core joins a
 * period to a model or a group with ` · ` (`Weekly · Opus`, `Gemini · 5 hours`),
 * so each side is read on its own.
 */
export function quotaWindowName(label: string): string {
  return label.split(' · ').map(quotaPeriod).join(' · ');
}

/** A window as the words before "limit": `weekly`, `5-hour` (`de 5 heures`), for a line that reads as a sentence. */
export function quotaLimitName(label: string): string {
  return label.split(' · ').map((part) => {
    const hours = /^(\d+(?:\.\d+)?) hours$/.exec(part)?.[1];
    if (hours !== undefined) return strings.quotas.limitHours.replace('{hours}', formatters().plain.format(Number(hours)));
    // A model or group name the core joins keeps its capitals; only a period reads as a word of the sentence.
    return part === 'Weekly' ? strings.quotas.limitWeekly : part === 'Monthly' ? strings.quotas.limitMonthly : part === 'Credits' ? strings.quotas.windowCredits.toLocaleLowerCase() : part;
  }).join(' · ');
}

function quotaPeriod(part: string): string {
  if (part === 'Weekly') return strings.quotas.windowWeekly;
  if (part === 'Monthly') return strings.quotas.windowMonthly;
  if (part === 'Credits') return strings.quotas.windowCredits;
  const hours = /^(\d+(?:\.\d+)?) hours$/.exec(part)?.[1];
  return hours === undefined ? part : strings.quotas.windowHours.replace('{hours}', formatters().plain.format(Number(hours)));
}

/** Up to one decimal, in the language's own digits: a percentage left on a quota. */
export function tenth(value: number): string {
  return formatters().plain.format(Math.round(value * 10) / 10);
}

export function duration(startedAt: number, endedAt: number | null): string {
  return elapsed((endedAt ?? Date.now()) - startedAt);
}

/**
 * The whole date and time, for the hover title of a relative or shortened stamp.
 * Every sidebar row and agent row draws one: `toLocaleString` with a locale
 * builds a new formatter per call, about half a millisecond each.
 */
export function exactTime(value: number): string {
  return formatters().exact.format(value);
}

/** `Tuesday 30 September 2026 at 10:31:05`: every message builds one, so the formatter is kept. */
export function fullTime(value: number): string {
  return formatters().full.format(value);
}

/** Builds what the time of a message is written with while its person still types: 8 ms of the picture that answers Enter. */
export function readyMessageTime(): void {
  for (const write of [clockTime, fullTime]) whenIdle(() => void write(Date.now()));
}

export function time(value: number): string {
  return formatters().clock.format(new Date(value));
}

/** `10:31`: the hour and minute alone. */
export function dayClock(value: number): string {
  return formatters().dayClock.format(value);
}

/** `Tuesday 15 September`: the heading over a day's messages or a chart's day. */
export function longDay(value: number): string {
  return formatters().longDay.format(value);
}

/** `10:31` today, `Tue 10:31` within the week, `12 Sep 10:31` before that: when a turn finished. */
export function clockTime(value: number, now = Date.now()): string {
  const set = formatters();
  const then = new Date(value);
  const today = new Date(now);
  if (then.toDateString() === today.toDateString()) return set.dayClock.format(then);
  if (now - value < 6 * 86_400_000) return set.weekday.format(then);
  return `${set.calendar.format(then)} ${set.dayClock.format(then)}`;
}

/** `12s`, `4m 41s`, `1h 02m` (`3 min 30 s` in French): the one duration style, a turn's footer, a tool, a subagent and a trace alike. */
export function elapsed(ms: number): string {
  const units = strings.units.elapsed;
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (seconds < 60) return fill(units.seconds, { s: String(seconds) });
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return fill(units.minutes, { m: String(minutes), s: String(seconds % 60).padStart(2, '0') });
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return fill(units.hours, { h: String(hours), m: String(minutes % 60).padStart(2, '0') });
  // A day of work reads in days: `70d 16h`, never `1696h 04m`.
  return fill(units.days, { d: String(Math.floor(hours / 24)), h: String(hours % 24).padStart(2, '0') });
}

/** A day and an hour: what a quota window's reset reads as. */
export function weekdayTime(value: number): string {
  return formatters().weekday.format(new Date(value));
}

/** A weekday within the next seven local dates, otherwise a date; keep the screen's preferred clock. */
export function quotaResetTime(value: number, now = Date.now()): string {
  const set = formatters();
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  const week = new Date(today);
  week.setDate(week.getDate() + 7);
  const sameYear = new Date(value).getFullYear() === today.getFullYear();
  const date = value >= today.getTime() && value < week.getTime() ? set.quotaDay : sameYear ? set.calendar : set.quotaYear;
  return `${date.format(value)} ${set.dayClock.format(value)}`;
}

/** `512`, `84.4K`, `1.2M`, `3.4B` in English, `84,4 k` in French: a token count in a chip or a title. */
export function formatTokens(value: number): string {
  return formatters().counter.format(value);
}

/** Every digit of a count, grouped the way the language groups them. */
export function count(value: number): string {
  return formatters().plain.format(value);
}

/** A fractional credit balance must not round a positive allowance to zero. */
export function creditBalance(value: number): string {
  return formatters().credits.format(value);
}

export function json(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2) ?? String(value);
  } catch {
    return String(value);
  }
}

/** A share out of 100, whole or to a tenth, written as the language writes it: `19%`, `19 %` in French. */
export function percent(value: number, tenths = false): string {
  return formatters().share.format((tenths ? Math.round(value * 10) / 10 : Math.round(value)) / 100);
}

/**
 * The one rule for when something happened, on every row and line: "now"
 * under a minute, "4m" and "2h" under a day, then the date ("Sep 3"), with
 * its year once it is another year's.
 */
export function ago(value: number, now = Date.now()): string {
  const delta = now - value;
  if (delta < 60_000) return strings.time.now;
  if (delta < 3_600_000) return fill(strings.time.minutes, { n: String(Math.floor(delta / 60_000)) });
  if (delta < 86_400_000) return fill(strings.time.hours, { n: String(Math.floor(delta / 3_600_000)) });
  return calendarDay(value, now);
}

/** The same rule inside a sentence: "4m ago", "2h ago", then the date alone. */
export function relativeTime(value: number, now = Date.now()): string {
  const delta = Math.max(0, now - value);
  if (delta < 60_000) return strings.time.now;
  if (delta < 3_600_000) return fill(strings.time.minutesAgo, { n: String(Math.floor(delta / 60_000)) });
  if (delta < 86_400_000) return fill(strings.time.hoursAgo, { n: String(Math.floor(delta / 3_600_000)) });
  return calendarDay(value, now);
}

function calendarDay(value: number, now: number): string {
  const set = formatters();
  return new Date(value).getFullYear() === new Date(now).getFullYear() ? set.calendar.format(value) : set.quotaYear.format(value);
}

/** The first line of a prompt, cut at a word for a sidebar row (the core's cut): `...` marks it, so it never reads as the whole sentence. */
export function titleFrom(prompt: string, max = 60): string {
  const line = prompt.trim().split('\n')[0]?.trim() ?? '';
  if (line.length <= max) return line;
  const cut = line.slice(0, max);
  const atWord = cut.lastIndexOf(' ');
  return `${(atWord > max / 2 ? cut.slice(0, atWord) : cut).trimEnd()}...`;
}

/** A folder with the user's home folded to `~`, the part that tells two projects apart. */
export function homePath(path: string): string {
  return path.replace(/^(\/home\/[^/]+|\/Users\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)(?=[/\\]|$)/, '~');
}

/**
 * A folder short enough for one line beside a project's name: the home folded
 * to `~`, then, past its root and two folders, the middle cut to `…`.
 * `C:\Users\me\Documents\GitHub\boite` reads `~\…\GitHub\boite`. The root
 * stays: `~`, a drive, a network share or POSIX's `/`.
 */
export function shortPath(path: string): string {
  const folded = homePath(path);
  const separator = /[\\/]/.exec(folded)?.[0] ?? '/';
  const parts = folded.replace(/[\\/]+$/, '').split(/[\\/]/);
  // `\\server\share\…` splits to two empty parts before the server: the share is the root.
  const root = folded.startsWith('\\\\') ? 4 : 1;
  if (parts.length <= root + 2) return folded;
  return [...parts.slice(0, root), '…', ...parts.slice(-2)].join(separator);
}

/** A project's name as the user reads it: the drafts in the app's own language, any other as the core named it. */
export function projectName(project: { name: string; kind?: 'drafts' } | null | undefined): string {
  if (!project) return '';
  return project.kind === 'drafts' ? strings.drafts.name : project.name;
}

/** A project's name for a line that cannot cut it itself, a toast or a tooltip: past `max` characters it ends in an ellipsis. */
export function shortProjectName(project: { name: string; kind?: 'drafts' } | null | undefined, max = 40): string {
  const chars = Array.from(projectName(project));
  return chars.length <= max ? chars.join('') : `${chars.slice(0, max - 1).join('').trimEnd()}\u2026`;
}

/** A file's name for a message that quotes it: a long one loses its middle and keeps its extension. */
export function shortFileName(name: string): string {
  const chars = Array.from(name);
  return chars.length <= 60 ? name : `${chars.slice(0, 43).join('').trimEnd()}\u2026${chars.slice(-16).join('').trimStart()}`;
}

/** How the core names a council's salon (`council/store.ts`), in English whatever the reader's language. */
const SALON_TITLE = 'Council · ';

/** A thread's title as the app shows it: a council's salon is named in the reader's language. */
export function threadTitle(thread: { title: string; councilId?: string | null }): string {
  return thread.councilId && thread.title.startsWith(SALON_TITLE) ? fill(strings.council.title, { topic: thread.title.slice(SALON_TITLE.length) }) : thread.title;
}

/** A provider's name as the owning machine lists it; its id once the machine no longer lists it. */
export function providerName(owner: { providers: readonly { id: string; name: string }[] }, providerId: string): string {
  return owner.providers.find((entry) => entry.id === providerId)?.name ?? providerId;
}

/**
 * `Claude · Opus 5.5`: the provider's name, then the model's, as the owning
 * machine lists them. A provider or model the machine no longer lists keeps
 * its id, so a row still says what ran it.
 */
export function agentLabel(
  owner: { providers: { id: string; name: string }[]; modelsOf(providerId: string, accountId: string | null): { id: string; name: string }[] },
  thread: { providerId: string; accountId: string; model: string | null }
): string {
  const provider = providerName(owner, thread.providerId);
  if (!thread.model) return provider;
  const model = owner.modelsOf(thread.providerId, thread.accountId).find((entry) => entry.id === thread.model)?.name ?? thread.model;
  // An agent whose one model bears its own name (Echo) reads once, not "Echo · Echo".
  return model === provider ? provider : `${provider} · ${model}`;
}

export function listNames(names: readonly string[]): string {
  try { return new Intl.ListFormat(formatLocale(), { type: 'conjunction' }).format(names); } catch { return names.join(', '); }
}
