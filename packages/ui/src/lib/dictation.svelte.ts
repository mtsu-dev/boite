import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from './client';
import { dictations } from './dictations.svelte';
import { pageShows } from './microphone';
import { EngineLeft, SpeechHearing } from './speech-hearing';
import { SpeechRecorder, microphoneError } from './speech-recorder';
import { SpokenWords, type SpokenBox } from './spoken-words';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { VoiceNote, type RecordingFormat } from './voice-note';
import { voice } from './voice-prefs.svelte';

/** Where the words of a dictation go, or the file of a voice note. */
export interface SpokenInto {
  store: Store;
  /** What names the message box it began in (`boxName`). */
  of: string;
  box: SpokenBox;
  /** A note instead of words, in this format. */
  note: RecordingFormat | null;
  attach: (files: File[]) => void;
}

/**
 * One dictation or voice note, from the press on the microphone to its last word in the box. It belongs to no component:
 * the person may open a picture, the settings or another conversation while they speak. Only a page out of sight closes
 * the microphone.
 */
export class Dictation {
  readonly store: Store;
  readonly of: string;
  readonly note: boolean;
  phase = $state<'opening' | 'recording' | 'transcribing' | 'error'>('opening');
  seconds = $state(0);
  /** Why it failed, and why its words do not come for now. */
  error = $state('');
  trouble = $state('');
  needsSetup = $state(false);
  engine = $state<'local' | 'api'>('local');
  /** There is a recording that can be heard again. */
  keeps = $state(false);
  /** The live recorder's analyser while it records, for the spectrum. */
  analyser = $state.raw<AnalyserNode | null>(null);
  readonly busy = $derived(this.phase !== 'error');

  #into: SpokenInto;
  #recorder: SpeechRecorder | VoiceNote | null = null;
  #hearing: SpeechHearing | null = null;
  #words: SpokenWords | null = null;
  #timer: ReturnType<typeof setInterval> | undefined;
  /** Ends it with its conversation, whatever it waits for. */
  #watch: ReturnType<typeof setInterval>;
  /** The microphone is open and the page shows, whatever the core still has to say. */
  #hears = false;
  #gone = false;
  /**
   * When a keyboard last composed something: a write to the box would break it
   * off. Android's compose the last word for as long as the box has the focus,
   * so one that rests is no reason to wait.
   */
  #composed = -Infinity;
  #deaf = new AbortController();

  private constructor(into: SpokenInto) {
    this.#into = into;
    this.store = into.store; this.of = into.of; this.note = into.note !== null;
    this.#watch = setInterval(() => this.#over(), 1000);
    const { signal } = this.#deaf;
    document.addEventListener('visibilitychange', () => this.#hidden(), { signal });
    document.addEventListener('compositionupdate', () => { this.#composed = performance.now(); }, { signal });
    document.addEventListener('compositionend', () => { this.#composed = -Infinity; }, { signal });
    window.addEventListener('pagehide', () => this.cancel(), { signal });
  }

  /** Opens the microphone. Called in the click itself: a browser grants it to nothing else. */
  static begin(into: SpokenInto): Dictation {
    dictations.of(into.store, into.of)?.cancel();
    dictations.rest();
    const begun = new Dictation(into);
    into.box.hold?.(true);
    dictations.all = [...dictations.all, begun];
    void (into.note ? begun.#record(into.note) : begun.#listen());
    return begun;
  }

  async #record(format: RecordingFormat): Promise<void> {
    const note = this.#recorder = new VoiceNote(format);
    try {
      let ended = false;
      await note.start(elapsed => { this.seconds = elapsed; }, () => { ended = true; void this.finish(); }, voice.current.microphoneId);
      const shows = await pageShows();
      if (this.#gone) { note.dispose(); return; }
      if (!shows) { this.cancel(); return; }
      this.analyser = note.analyser;
      this.phase = 'recording';
      if (ended) void this.finish();
    } catch (cause) { note.dispose(); this.#fail(cause); }
  }

  async #listen(): Promise<void> {
    const { store } = this, client = store.client!;
    const words = this.#words = new SpokenWords(this.#into.box), recorder = this.#recorder = new SpeechRecorder();
    try {
      let ended = false;
      const started = recorder.start((_level, elapsed) => { this.seconds = elapsed; }, () => { ended = true; void this.finish(); }, voice.current.microphoneId).then(async () => {
        // Android's question about the microphone hides the page: only one that stays hidden was left.
        const shows = await pageShows();
        if (this.#gone) recorder.dispose(); else if (shows) this.#hears = true; else if (this.phase === 'opening') this.cancel();
      });
      // A local engine starts loading its model while the user speaks. A core without it just answers later.
      void client.call('speech.warm', {}).catch(() => {});
      // A core from before dictation has no voice engine: name the machine to update instead of the raw RPC error.
      const asked = client.call('speech.status', {}).catch((cause: unknown) => {
        if (cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound) {
          throw new Error(fill(strings.speech.unsupportedDictation, { machine: store.core?.hostname ?? strings.app.name }));
        }
        throw cause;
      });
      const [status] = await Promise.all([asked, started]);
      if (this.#gone) { recorder.dispose(); return; }
      this.engine = status.engine;
      if (!status.ready) { this.needsSetup = true; throw new Error(store.owner ? strings.speech.setup : strings.speech.ownerSetup); }
      const write = (said: string, goesOn?: boolean) => this.#over() || (this.phase === 'recording' && performance.now() - this.#composed < 1500) ? null : words.write(said, goesOn);
      const hearing = this.#hearing = new SpeechHearing(store, status, recorder, write, cause => {
        if (cause instanceof EngineLeft) void this.finish(cause);
        else if (this.phase === 'recording') this.trouble = cause === null ? '' : `${strings.speech.previewFailed} ${microphoneError(cause)}`;
      });
      this.phase = 'recording'; this.analyser = recorder.analyser ?? null;
      this.#timer = setInterval(() => hearing.update(), hearing.interval);
      if (ended) void this.finish();
    } catch (cause) { recorder.dispose(); this.#fail(cause); }
  }

  /** The person is done: the words take their final form, or the note joins the message. `left`: why nobody hears it now. */
  async finish(left?: EngineLeft): Promise<void> {
    if (this.phase !== 'recording') return;
    this.phase = 'transcribing'; this.analyser = null; this.trouble = '';
    clearInterval(this.#timer);
    const recorder = this.#recorder;
    try {
      if (recorder instanceof VoiceNote) {
        const file = await recorder.stop();
        if (this.#over()) return;
        this.#into.attach([file]);
        this.#close();
        return;
      }
      await recorder!.finish();
      if (this.#gone) return;
      this.keeps = true;
      if (left) throw left;
    } catch (cause) { this.#fail(cause); return; }
    await this.retry();
  }

  /** Has the engine hear what is left of the recording, once more after it failed. */
  async retry(): Promise<void> {
    if (!this.keeps || !this.#hearing) return;
    this.phase = 'transcribing'; this.error = '';
    try {
      if (await this.#hearing.finish() === 'silence') throw new Error(strings.speech.silence);
      if (!this.#gone) this.#close();
    } catch (cause) { this.#fail(cause); }
  }

  #fail(cause: unknown): void {
    if (this.#gone) return;
    this.error = microphoneError(cause); this.phase = 'error'; this.analyser = null; this.trouble = '';
    clearInterval(this.#timer);
  }

  /** No microphone stays open behind a page out of sight. What was said is written all the same. */
  #hidden(): void {
    if (!document.hidden) return;
    if (this.phase === 'opening' && this.#hears) this.cancel();
    if (this.phase !== 'recording') return;
    if (this.#recorder instanceof SpeechRecorder && this.#recorder.voice) void this.finish(); else this.cancel();
  }

  /** Its microphone closes. What was said is written all the same, where it was said. */
  rest(): void {
    if (this.phase === 'opening' || this.phase === 'recording' && this.#recorder instanceof SpeechRecorder && !this.#recorder.voice) this.cancel();
    else void this.finish();
  }

  /** Whether it ended, as it does with its conversation: words written after that would bring the box back. */
  #over(): boolean {
    if (!this.#gone && this.#into.box.gone?.()) this.cancel();
    return this.#gone;
  }

  /** Ends it all where it is. The words already in the box stay. */
  cancel(): void {
    if (this.#gone) return;
    this.#hearing?.stop();
    this.#close();
  }

  /** The person wants none of it: the box is as it was before. */
  discard(): void {
    const words = this.#words;
    this.cancel();
    words?.discard();
  }

  #close(): void {
    this.#gone = true;
    clearInterval(this.#timer); clearInterval(this.#watch);
    this.#deaf.abort();
    this.#recorder?.dispose();
    this.analyser = null;
    this.#into.box.hold?.(false);
    dictations.all = dictations.all.filter(one => one !== this);
  }
}
