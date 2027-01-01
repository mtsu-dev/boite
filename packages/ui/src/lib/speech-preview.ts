import { secureId } from './secure-id';
import type { Client } from './client';
import { audioBase64, type Piece } from './speech-recorder';
import type { Write } from './spoken-words';
import { activeLocale } from './i18n.svelte';

/** The recording from one time on, when somebody spoke since another (`SpeechRecorder.piece`). */
type Listen = (from: number, heard: number) => Promise<Piece | null>;

/**
 * One preview at a time. Slow engines skip ticks instead of accumulating work.
 * The language the first preview hears is sent back with the next ones and the
 * final request, so a local engine detects it once per recording.
 *
 * An engine hears a few seconds at a time. What was said before the last cut
 * is not heard again until the end: its words stay, and the next ones follow.
 */
export class SpeechPreview {
  private pending: Promise<void> | null = null;
  private requestId: string | null = null;
  private stopped = false;
  /** What the engine heard so far, when it says. */
  language: string | undefined;
  /** Where the words that can still change begin, and those before them. */
  private from = 0;
  private settled = '';
  /** How far it was listened to. */
  private heard = 0;
  /** How far the words in the box go. */
  private written = 0;
  /** Where what is still to be written begins: the words before are the person's, who changed them. */
  rest = 0;

  constructor(
    private client: Client,
    private revision: string,
    private write: Write,
    private onerror: (error: unknown) => void,
  ) {}

  update(listen: Listen): void {
    if (this.stopped || this.pending) return;
    this.pending = this.run(listen).finally(() => { this.pending = null; });
  }

  /** The person changed the words in the box: what comes next is heard from where these end. */
  taken(): void {
    this.rest = this.from = this.heard = this.written;
    this.settled = '';
  }

  private async run(listen: Listen): Promise<void> {
    try {
      let words = '';
      for (;;) {
        const piece = await listen(this.from, this.heard);
        if (this.stopped) return;
        if (!piece) break;
        this.requestId = secureId();
        const result = await this.client.call('speech.transcribe', {
          requestId: this.requestId, revision: this.revision, audio: audioBase64(piece.audio), preview: true, appLanguage: activeLocale(),
          ...(this.language ? { language: this.language } : {}),
        });
        if (result.language) this.language = result.language;
        if (this.stopped) return;
        this.heard = piece.to;
        words = [this.settled, result.text.trim()].filter(Boolean).join(' ');
        if (!piece.cut) break;
        // The words after the cut come with these, so that none leaves the box in between.
        this.settled = words; this.from = piece.to;
      }
      if (!words) return;
      const wrote = this.write(words);
      if (wrote) this.written = this.heard; else if (wrote === false) this.taken();
    } catch (error) {
      if (!this.stopped) { this.stopped = true; this.onerror(error); }
    } finally { this.requestId = null; }
  }

  async stop(): Promise<void> {
    this.stopped = true;
    if (this.requestId) await this.client.call('speech.cancel', { requestId: this.requestId }).catch(() => {});
    await this.pending;
  }
}
