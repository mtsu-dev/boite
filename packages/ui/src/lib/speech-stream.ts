import type { Client } from './client';
import { secureId } from './secure-id';
import { audioBase64, wavAfter } from './speech-recorder';
import type { Write } from './spoken-words';

/** What a text says after the words already taken from it, from a whole word on when those have changed since; and whether it goes on with the last of them. */
function after(taken: string, text: string): [words: string, joined: boolean] {
  let same = 0;
  while (same < taken.length && same < text.length && taken[same] === text[same]) same++;
  const goesOn = same === taken.length || same === text.length;
  const rest = text.slice(goesOn ? same : text.lastIndexOf(' ', same) + 1);
  return [rest.trim(), goesOn && same > 0 && /^\S/.test(rest)];
}

/** One incremental upload at a time. Finish sends exactly the audio not yet acknowledged. */
export class SpeechStream {
  private id = secureId();
  private sequence = 0;
  private submitted = 0;
  private closed = false;
  /** The whole text when its words were last written, and that of the words the person took. */
  private written = '';
  private taken = '';
  private failure: unknown;
  private failed = false;
  private pending: Promise<void> | null = null;
  private ready: Promise<void>;

  constructor(private client: Client, private revision: string, private write: Write, private onerror: (error: unknown) => void) {
    this.ready = client.call('speech.streamStart', { requestId: this.id, revision }).then(() => {}, error => this.fail(error));
  }
  private params() { return { requestId: this.id, revision: this.revision, sequence: this.sequence }; }
  private fail(error: unknown): void {
    if (this.failed) return;
    this.failed = true; this.failure = error;
    if (!this.closed) this.onerror(error);
  }
  update(snapshot: () => Promise<Uint8Array | null>): void {
    if (this.closed || this.failed || this.pending) return;
    this.pending = this.run(snapshot).finally(() => { this.pending = null; });
  }
  private async run(snapshot: () => Promise<Uint8Array | null>): Promise<void> {
    try {
      await this.ready;
      if (this.closed || this.failed) return;
      const audio = await snapshot();
      if (this.closed || !audio) return;
      const result = await this.client.call('speech.streamChunk', { ...this.params(), audio: audioBase64(audio) });
      this.submitted += audio.length - 44; this.sequence++;
      if (!this.closed) this.say(result.text);
    } catch (error) { this.fail(error); }
  }
  /** Has the words of this whole text written, but those the person took. */
  say(text: string, write = this.write): void {
    const [words, joined] = after(this.taken, text);
    if (!words) return;
    const wrote = write(words, joined);
    if (wrote === null) return;
    if (!wrote) {
      this.taken = this.written;
      const [more, goesOn] = after(this.taken, text);
      if (more) write(more, goesOn);
    }
    // A space at its end is not in the box.
    this.written = text.trimEnd();
  }
  async finish(audio: Uint8Array): Promise<string> {
    this.closed = true;
    await this.pending; await this.ready;
    if (this.failed) { await this.stop(); throw this.failure; }
    if (this.submitted > audio.length - 44) { await this.stop(); throw new Error('speech: streamed audio exceeds the recording'); }
    const remaining = this.submitted < audio.length - 44 ? wavAfter(audio, this.submitted / 2) : undefined;
    try {
      const result = await this.client.call('speech.streamFinish', { ...this.params(), ...(remaining ? { audio: audioBase64(remaining) } : {}) });
      return result.text;
    } catch (error) { await this.stop(); throw error; }
  }
  async stop(): Promise<void> {
    this.closed = true;
    await this.client.call('speech.cancel', { requestId: this.id }).catch(() => {});
    await this.pending; await this.ready;
  }
}
