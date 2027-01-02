import type { SpeechStatus } from '@boite/contracts';
import { secureId } from './secure-id';
import type { Client } from './client';
import { audioBase64, SPEECH_PART_SECONDS, type SpeechRecorder } from './speech-recorder';
import type { Write } from './spoken-words';
import { activeLocale } from './i18n.svelte';
import { strings } from './strings';

/** The recording as the engine hears it: times are seconds from its beginning. */
export type Tape = Pick<SpeechRecorder, 'voice' | 'end' | 'piece' | 'part' | 'chunk' | 'after' | 'rests' | 'forget'>;

/** A part this long has its last hearing when nobody speaks, and an engine that writes meanwhile begins anew at a pause from `LONG` on. */
const PAUSED = 30, LONG = 80;
/** Nobody says anything in less than this. */
const WORD = 0.2;

/** The engine is a provider by now, and was on the person's own machine when they spoke: they decide whether it gets what they said. */
export class EngineLeft extends Error {}

const joined = (...texts: string[]) => texts.filter(Boolean).join(' ');

/** What a text says after the words already taken from it, from a whole word on when those have changed since; and whether it goes on with the last of them. */
function after(taken: string, text: string): [words: string, joined: boolean] {
  let same = 0;
  while (same < taken.length && same < text.length && taken[same] === text[same]) same++;
  const goesOn = same === taken.length || same === text.length;
  const rest = text.slice(goesOn ? same : text.lastIndexOf(' ', same) + 1);
  return [rest.trim(), goesOn && same > 0 && /^\S/.test(rest)];
}

/**
 * Has the engine write a dictation down while it is made, then once more for the last time. One request at a time: a slow
 * engine skips ticks instead of piling up work.
 *
 * Most engines hear a few seconds at a time. What was said before the last cut is not heard again until its part has its
 * last hearing: its words stay, and the next ones follow. Others write the whole text while it is made and get each second
 * once. The core takes two minutes at once, so the beginning of a longer dictation has its last hearing while the person
 * goes on.
 *
 * The engine may give no words: it ended, or its provider refused. All that was said is still there, so it is asked again,
 * later and later, and the core starts an engine that ended once more. What was said for an engine on the person's own
 * machine goes to a provider only once they ask for it (`finish` after an `EngineLeft`).
 */
export class SpeechHearing {
  /** The words that had their last hearing. Then those of each piece that still waits for it, with where the piece ends. Then those that can still change, and where they begin. */
  private sure = '';
  private settled: { to: number; text: string }[] = [];
  private tail = '';
  private from = 0;
  /** How far it was listened to, and how far the words in the box go. */
  private heard = 0;
  private written = 0;
  /** Where what waits for its last hearing begins: the words before are sure, or the person's, who changed them. */
  private rest = 0;
  /** The whole text when its words were last written, and that of the words the person took. */
  private whole = '';
  private taken = '';
  /** A recording that goes to the core in pieces: the number of the next one, and how far it got. */
  private stream: { id: string; sequence: number; far: number } | null = null;
  /** What the core listens to now, and whether its words can still change. */
  private asked: { id: string; early: boolean } | null = null;
  private pending: Promise<void> | null = null;
  /** How many times in a row the core gave no words, and when it is asked again. */
  private misses = 0;
  private next = 0;
  /** The person is done, and then: nothing of it is wanted any more. */
  private closing = false;
  /** What the box did not take when it came. */
  private owed: string | null = null;
  /** A provider that the person chose meanwhile. */
  private provider: SpeechStatus | null = null;
  private gone = false;
  /** What the engine heard so far, when it says: a local one finds it out once per recording. */
  private language: string | undefined;

  constructor(
    /** The machine, whose connection may be another one later. */
    private readonly machine: { readonly client: Client | null },
    private status: SpeechStatus,
    private readonly tape: Tape,
    private readonly write: Write,
    /** Why there are no words for now, or null once there are again. */
    private readonly ontrouble: (cause: unknown) => void,
  ) {}

  private get client(): Client {
    if (!this.machine.client) throw new Error(strings.errors.notConnectedHere);
    return this.machine.client;
  }

  /** How long between two hearings, in milliseconds. */
  get interval(): number { return this.status.streaming ? 400 : Math.max(1000, this.status.previewIntervalMs ?? 2500); }

  /** Time to listen to what was said since the last time. */
  update(): void {
    if (this.closing || this.pending) return;
    this.again();
    if (performance.now() < this.next) return;
    this.pending = this.listen().then(() => {
      // That a stream began says nothing yet of its words.
      if (this.stream?.sequence === 0) return;
      if (this.misses > 1) this.ontrouble(null);
      this.misses = 0;
    }, cause => this.miss(cause)).finally(() => { this.pending = null; });
  }

  private async listen(): Promise<void> {
    // Somebody who says nothing for a moment waits for no words.
    void (await this.settle(SPEECH_PART_SECONDS) || await (this.status.streaming ? this.follow() : this.hear()) || await this.settle(PAUSED));
  }

  private async miss(cause: unknown): Promise<void> {
    this.letGo();
    if (this.closing) return;
    this.misses++;
    this.next = performance.now() + Math.min(8000, 1000 * 2 ** this.misses);
    if (this.misses > 1) this.ontrouble(cause);
    await this.greet().catch(left => this.ontrouble(left));
  }

  /** The settings may have changed meanwhile, and the revision with them. */
  private async greet(): Promise<void> {
    const status = await this.machine.client?.call('speech.status', {}).catch(() => null);
    if (!status?.ready) return;
    if (this.status.engine === 'local' && status.engine === 'api') { this.provider = status; throw new EngineLeft(strings.speech.engineLeft); }
    this.status = status;
  }

  /** Has the core stop listening to what it hears now. */
  private letGo(): void {
    const requestId = this.stream?.id ?? this.asked?.id;
    this.stream = null;
    if (requestId) void this.machine.client?.call('speech.cancel', { requestId }).catch(() => {});
  }

  private async transcribe(wav: Uint8Array, preview: boolean): Promise<string> {
    const requestId = secureId();
    this.asked = { id: requestId, early: preview };
    try {
      const result = await this.client.call('speech.transcribe', {
        requestId, revision: this.status.revision, audio: audioBase64(wav), ...(preview ? { preview } : {}), appLanguage: activeLocale(),
        ...(this.language ? { language: this.language } : {}),
      });
      if (preview && result.language) this.language = result.language;
      return result.text.trim();
    } finally { this.asked = null; }
  }

  /** A first hearing: its words can still change. */
  private async hear(): Promise<boolean> {
    for (let words = ''; ;) {
      const piece = await this.tape.piece(this.from, this.heard, this.interval <= 1000 ? 4 : 12);
      if (this.closing) return true;
      if (!piece) { if (words) this.put(words); return !!words; }
      const text = await this.transcribe(piece.audio, true);
      if (this.closing) return true;
      this.heard = piece.to; this.tail = text;
      if (piece.cut) { this.settled.push({ to: piece.to, text }); this.tail = ''; this.from = piece.to; }
      words = this.words();
      // The words after the cut come with these, so that none leaves the box in between.
      if (!piece.cut) { if (words) this.put(words); return true; }
    }
  }

  /** The last hearing of the first part of what is left, once there is this much of it. */
  private async settle(least: number): Promise<boolean> {
    if (this.stream || this.tape.voice < this.rest + WORD) return false;
    const part = await this.tape.part(this.rest, least, this.settled.map(({ to }) => to));
    if (!part || this.gone) return false;
    this.sureUntil(part.to, await this.transcribe(part.audio, false));
    return true;
  }

  private sureUntil(to: number, text: string): void {
    if (this.gone) return;
    this.sure = joined(this.sure, text);
    this.settled = this.settled.filter(piece => piece.to > to);
    if (this.from < to) { this.from = to; this.tail = ''; }
    this.heard = Math.max(this.heard, to);
    this.rest = to;
    const words = this.words();
    if (!words || this.put(words)) this.tape.forget(to);
  }

  /** Hands over what was said since the last time to an engine that writes meanwhile. */
  private async follow(): Promise<boolean> {
    const { revision } = this.status;
    if (!this.stream) {
      const stream = this.stream = { id: secureId(), sequence: 0, far: this.rest };
      await this.client.call('speech.streamStart', { requestId: stream.id, revision });
      return true;
    }
    const stream = this.stream, long = stream.far - this.rest;
    if (long >= SPEECH_PART_SECONDS || (long >= LONG && this.tape.rests(stream.far))) {
      this.sureUntil(stream.far, await this.end(stream));
      return true;
    }
    const chunk = await this.tape.chunk(stream.far);
    if (!chunk || this.gone) return false;
    const { text } = await this.client.call('speech.streamChunk', { requestId: stream.id, revision, sequence: stream.sequence, audio: audioBase64(chunk.audio) });
    stream.sequence++; stream.far = chunk.to;
    const words = joined(this.sure, text);
    if (!this.closing && words) this.put(words);
    return true;
  }

  /** Nothing more comes to it: the whole of what it wrote. */
  private async end({ id, sequence }: NonNullable<SpeechHearing['stream']>, rest?: Uint8Array): Promise<string> {
    const { text } = await this.client.call('speech.streamFinish', { requestId: id, revision: this.status.revision, sequence, ...(rest ? { audio: audioBase64(rest) } : {}) });
    this.stream = null;
    return text.trim();
  }

  private words(): string { return joined(this.sure, ...this.settled.map(({ text }) => text), this.tail); }

  /** Has all these words written. Says no when that is for later, or when the person changed those before: what follows them is still to be heard. */
  private put(text: string): boolean {
    this.owed = null;
    if (this.status.streaming) {
      const [words, goesOn] = after(this.taken, text);
      if (words) {
        const wrote = this.write(words, goesOn);
        if (wrote === null) { this.owed = text; return false; }
        if (!wrote) {
          this.taken = this.whole;
          const [more, goesOnToo] = after(this.taken, text);
          if (more) this.write(more, goesOnToo);
        }
      }
      this.whole = text;
      return true;
    }
    const wrote = this.write(text);
    if (wrote === null) this.owed = text;
    if (wrote) this.written = this.heard;
    else if (wrote === false) {
      this.rest = this.from = this.heard = this.written;
      this.sure = this.tail = ''; this.settled = [];
    }
    return !!wrote;
  }

  /** Has what the box did not take written now. Says whether nothing is left of it. */
  private again(): boolean { return this.owed === null || this.put(this.status.streaming ? this.owed : this.words()); }

  /** The microphone is closed: the words take their final form. Fails when the engine gives none, asked twice, and when it is a provider by now: asked again, the provider gets what was said. */
  async finish(): Promise<'written' | 'silence'> {
    this.closing = true;
    if (this.provider) { this.status = this.provider; this.provider = null; }
    // A first hearing under way is given up for the last one. A stream keeps what it has heard.
    if (this.asked?.early) this.letGo();
    await this.pending;
    if (this.provider) throw new EngineLeft(strings.speech.engineLeft);
    this.misses = 0;
    while (!this.gone) {
      try {
        const over = await this.last();
        if (over) return over;
      } catch (cause) {
        if (this.gone) break;
        this.letGo();
        if (++this.misses > 1) throw cause;
        await this.greet();
      }
    }
    return 'written';
  }

  /** Hears what is left, or the next part of it while that is too long. */
  private async last(): Promise<'written' | 'silence' | null> {
    const { stream, rest } = this;
    if (rest && this.tape.voice < rest + WORD) {
      this.letGo();
      // The person may have changed the words these follow: then there is more to hear.
      return this.again() ? 'written' : null;
    }
    if (this.tape.end - rest > SPEECH_PART_SECONDS && (stream ? await this.follow() : await this.settle(SPEECH_PART_SECONDS))) return null;
    const text = stream ? await this.end(stream, this.tape.end > stream.far ? await this.tape.after(stream.far) : undefined)
      : await this.transcribe(await this.tape.after(rest), false);
    if (this.gone) return 'written';
    const words = joined(this.sure, text);
    if (!words) return this.written || this.whole ? 'written' : 'silence';
    this.heard = this.tape.end;
    return this.put(words) ? 'written' : null;
  }

  /** Nothing of it is wanted any more. */
  stop(): void {
    this.closing = this.gone = true;
    this.letGo();
  }
}
