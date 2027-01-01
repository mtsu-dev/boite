<script lang="ts">
  import { secureId } from '../lib/secure-id';
  import { AudioLines, Square, Check, Mic, X, LoaderCircle, RotateCcw, Settings2, Trash2 } from '@lucide/svelte';
  import { Closing } from '../lib/closing.svelte';
  import { floating } from '../lib/floating';
  import DictationSpectrum from './DictationSpectrum.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { recordingFormat, VoiceNote, type RecordingFormat } from '../lib/voice-note';
  import type { Choice, Store } from '../lib/store.svelte';
  import { RpcErrorCode } from '@boite/contracts';
  import { RpcFailure, type Client } from '../lib/client';
  import { SpeechRecorder, audioBase64, fetchCaptureScript, microphoneError, wavAfter } from '../lib/speech-recorder';
  import { pageShows } from '../lib/microphone';
  import { SpokenWords, type SpokenBox } from '../lib/spoken-words';
  import { whenIdle } from '../lib/idle';
  import { SpeechPreview } from '../lib/speech-preview';
  import { SpeechStream } from '../lib/speech-stream';
  import { fill, strings } from '../lib/strings';
  import { activeLocale } from '../lib/i18n.svelte';
  import { voice } from '../lib/voice-prefs.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { linuxShell } from '../lib/shell-platform';
  let { store, choice = null, onfiles, box, onbusy, onerror }: {
    store: Store;
    choice?: Choice | null;
    onfiles?: (files: File[]) => void;
    /** The message box as it is now: the words go in it while they are spoken. */
    box: () => SpokenBox;
    onbusy: (busy: boolean) => void;
    /** What went wrong, for the composer to say; empty once it no longer holds. */
    onerror: (error: string) => void;
  } = $props();
  let phase = $state<'idle' | 'opening' | 'recording' | 'transcribing' | 'error'>('idle');
  let seconds = $state(0);
  let error = $state('');
  let needsSetup = $state(false);
  let engine = $state<'local' | 'api'>('local');
  let recorder: SpeechRecorder | null = null;
  let note: VoiceNote | null = null;
  let format = $state<RecordingFormat | null>(null);
  let recordingNote = $state(false);
  let checking = $state(false);
  // A probe may finish after the picker first shows this choice. Ask again when its catalog changes.
  const offered = $derived(choice ? store.modelOf(choice)?.media?.join(',') : undefined);
  $effect(() => {
    const target = store.client;
    void offered;
    format = null;
    checking = false;
    // Raw audio off, or a build without the experiment: every model gets the transcript, so there is nothing to ask.
    if (!experimentOn('raw-audio') || !voice.current.rawAudio || !target || !choice?.model || !onfiles || store.connection !== 'ready') return;
    const { providerId, accountId, model } = choice;
    let current = true;
    checking = true;
    void target.call('drafts.media', { providerId, accountId, model }).then(media => {
      if (current) format = recordingFormat(media.audio ?? []);
    }, () => { /* An older host only offers dictation. */ }).finally(() => { if (current) checking = false; });
    return () => { current = false; };
  });
  /** The live recorder's analyser while it records, for the spectrum. */
  let analyser = $state.raw<AnalyserNode | null>(null);
  let audio = $state.raw<Uint8Array | null>(null);
  /** The microphone is open and the page shows, whatever the core still has to say. */
  let hears = false;
  let requestId: string | null = null;
  let generation = 0;
  let revision = '';
  let disposed = false;
  let client: Client | null = null;
  /** Whichever of the two the engine works with, kept until the words are final. */
  let preview: SpeechPreview | null = null;
  let stream: SpeechStream | null = null;
  /** This dictation's words in the box. */
  let words: SpokenWords | null = null;
  /**
   * When a keyboard last composed something: a write to the box would break it
   * off. Android's compose the last word for as long as the box has the focus,
   * so one that rests is no reason to wait.
   */
  let composed = -Infinity;
  let previewTimer: ReturnType<typeof setInterval> | null = null;
  function stopPreview() {
    if (previewTimer) clearInterval(previewTimer);
    previewTimer = null;
    return preview?.stop();
  }
  /** Ends it all where it is. The words already in the box stay. */
  function cancel() {
    generation++;
    void stopPreview(); preview = null; words = null;
    void stream?.stop(); stream = null;
    note?.dispose(); note = null; recordingNote = false;
    recorder?.dispose(); recorder = null; audio = null; analyser = null;
    if (requestId && client) void client.call('speech.cancel', { requestId }).catch(() => {});
    requestId = null; phase = 'idle'; onbusy(false); onerror('');
  }
  /** The person wants none of it: the box is as it was before. */
  function discard() { const said = words; cancel(); said?.discard(); }
  function finish() { audio = null; preview = null; stream = null; words = null; phase = 'idle'; onbusy(false); onerror(''); }
  onDestroy(() => { disposed = true; cancel(); });
  onMount(() => whenIdle(fetchCaptureScript));
  // Never a microphone open under another page.
  $effect(() => { if (store.page === 'settings' && untrack(() => phase === 'recording' || phase === 'opening')) untrack(cancel); });
  function fail(cause: unknown) { error = microphoneError(cause); phase = 'error'; analyser = null; onbusy(false); onerror(error); }
  async function start() {
    client = store.client;
    if (!client) return;
    const run = ++generation;
    error = ''; needsSetup = false; audio = null; seconds = 0; analyser = null; hears = false;
    phase = 'opening'; onbusy(true);
    recordingNote = !!format;
    if (!recordingNote) words = new SpokenWords(box());
    if (format) {
      const capture = note = new VoiceNote(format);
      try {
        let ended = false;
        await capture.start(elapsed => { seconds = elapsed; }, () => {
          ended = true;
          if (run === generation && phase === 'recording') void stop();
        }, voice.current.microphoneId);
        const shows = await pageShows();
        if (run !== generation || disposed) { capture.dispose(); return; }
        if (!shows) { cancel(); return; }
        analyser = capture.analyser;
        phase = 'recording';
        if (ended) void stop();
      } catch (cause) { capture.dispose(); if (run === generation && !disposed) fail(cause); }
      return;
    }
    // Permission is requested inside the click, before an RPC can consume activation.
    const capture = new SpeechRecorder(); recorder = capture;
    try {
      let captureEnded = false;
      const captureStarted = capture.start((_value, elapsed) => { seconds = elapsed; }, () => { captureEnded = true; if (phase === 'recording') void stop(); }, voice.current.microphoneId).then(async () => {
        // Android's question about the microphone hides the page: only one that stays hidden was left.
        const shows = await pageShows();
        if (run !== generation || disposed) capture.dispose(); else if (shows) hears = true; else if (phase === 'opening') cancel();
      });
      // A local engine starts loading its model while the user speaks. A core without it just answers later.
      void client.call('speech.warm', {}).catch(() => {});
      // A core from before dictation has no voice engine: name the machine to update instead of the raw RPC error.
      const statusPromise = client.call('speech.status', {}).catch((cause: unknown) => {
        if (cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound) {
          throw new Error(fill(strings.speech.unsupportedDictation, { machine: store.core?.hostname ?? strings.app.name }));
        }
        throw cause;
      });
      const [status] = await Promise.all([statusPromise, captureStarted]);
      if (run !== generation || disposed) { capture.dispose(); return; }
      engine = status.engine; revision = status.revision;
      if (!status.ready) { needsSetup = true; throw new Error(store.owner ? strings.speech.setup : strings.speech.ownerSetup); }
      phase = 'recording'; analyser = capture.analyser ?? null;
      const write = (said: string, joined?: boolean) => run !== generation || disposed || performance.now() - composed < 1500 ? null : words!.write(said, joined);
      const onLiveError = (cause: unknown) => {
        if (run === generation && !disposed && phase === 'recording') onerror(`${strings.speech.previewFailed} ${microphoneError(cause)}`);
      };
      if (status.streaming) {
        stream = new SpeechStream(client, revision, write, onLiveError);
        previewTimer = setInterval(() => stream?.update(() => capture.takeChunk()), 400);
      } else {
        preview = new SpeechPreview(client, revision, write, onLiveError);
        const interval = Math.max(1000, status.previewIntervalMs ?? 2500);
        previewTimer = setInterval(() => preview?.update((from, heard) => capture.piece(from, heard, interval <= 1000 ? 4 : 12)), interval);
      }
      if (captureEnded) void stop();
    } catch (cause) { capture.dispose(); if (run === generation && !disposed) fail(cause); }
  }
  async function stop() {
    if (phase !== 'recording') return;
    const run = generation;
    if (note) {
      phase = 'transcribing'; analyser = null;
      try {
        const file = await note.stop();
        if (run !== generation || disposed) return;
        onfiles?.([file]);
        cancel();
      } catch (cause) { if (run === generation && !disposed) fail(cause); }
      return;
    }
    if (!recorder) return;
    phase = 'transcribing'; analyser = null;
    onerror('');
    const drained = stopPreview();
    const liveStream = stream;
    try {
      const recording = await recorder.stop(); await drained;
      if (run !== generation || disposed) { await liveStream?.stop(); return; }
      audio = recording;
      if (liveStream) {
        // A stream that failed leaves the recording to be heard as a whole.
        const text = await liveStream.finish(recording).catch(() => undefined);
        if (run !== generation || disposed) return;
        if (text === undefined) { await transcribe(); return; }
        if (!text.trim()) throw new Error(strings.speech.silence);
        settle(text); finish();
      } else await transcribe();
    }
    catch (cause) { await liveStream?.stop(); if (run === generation && !disposed) fail(cause); }
  }
  /** Writes the final words. Says no when the person took those before meanwhile: what follows them is still to be heard. */
  function settle(text: string): boolean {
    if (stream) { stream.say(text, (said, joined) => words!.write(said, joined)); return true; }
    if (words!.write(text.trim())) return true;
    preview!.taken();
    return false;
  }
  /** Hears the whole recording once more, or what comes after the words the person made theirs. */
  async function transcribe() {
    if (!audio || !client) return;
    const run = generation;
    phase = 'transcribing'; onbusy(true); onerror('');
    try {
      for (;;) {
        const from = preview?.rest ?? 0;
        // The core refuses what is shorter than a word.
        if (from && from + 0.2 > (recorder?.voice ?? 0)) break;
        requestId = secureId();
        const piece = from ? wavAfter(audio, Math.round(from * 16000)) : audio, heard = preview?.language;
        const result = await client.call('speech.transcribe', { requestId, revision, audio: audioBase64(piece), appLanguage: activeLocale(), ...(heard ? { language: heard } : {}) });
        if (run !== generation || disposed) return;
        if (!result.text.trim()) { if (from) break; throw new Error(strings.speech.silence); }
        if (settle(result.text)) break;
      }
      finish();
    } catch (cause) { if (run === generation && !disposed) fail(cause); }
    finally { if (run === generation) requestId = null; }
  }
  /** Something to throw away: a recording under way or kept for a retry. */
  const holding = $derived(phase === 'opening' || phase === 'recording' || phase === 'transcribing' || (phase === 'error' && !!audio));
  const busy = $derived(phase === 'opening' || phase === 'transcribing');
  const clock = $derived(`${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`);
  const noteMode = $derived(phase === 'idle' ? !!format : recordingNote);
  const label = $derived(phase === 'recording' ? (noteMode ? strings.speech.stopNote : strings.speech.stop)
    : (noteMode ? strings.speech.startNote : strings.speech.start));
  let microphone = $state<HTMLButtonElement>();
  /** The Linux app's webview grants no microphone: the button says so instead of opening a panel that can only fail. */
  const blocked = linuxShell();
  /**
   * The recording's own menu floats at the composer's corner beside the
   * microphone: under the composer, or above it when the window has no room
   * below inside the chat's card (a terminal drawer under it keeps its tabs).
   * Nothing in the composer moves while it runs but the box, which grows with
   * its words, and the menu never covers these.
   */
  const inline = $derived(recordingNote && holding);
  const panel = new Closing();
  $effect(() => { if (phase === 'idle' || noteMode) panel.hide(); else panel.show(); });
  function keydown(event: KeyboardEvent) {
    // Under Settings the dictation is out of sight: the key is not for it.
    if (store.page !== 'settings' && phase !== 'idle' && event.key === 'Escape') { event.preventDefault(); event.stopImmediatePropagation(); discard(); }
  }
  /** No microphone stays open behind a page out of sight. What was said is written all the same. */
  function hidden() {
    if (!document.hidden) return;
    if (phase === 'opening' && hears) cancel();
    if (phase !== 'recording') return;
    if (recorder?.voice && !note) void stop(); else cancel();
  }
</script>

<svelte:window onkeydowncapture={keydown} onpagehide={cancel} />
<svelte:document onvisibilitychange={hidden} oncompositionupdate={() => { composed = performance.now(); }} oncompositionend={() => { composed = -Infinity; }} />

<div class="dictation" data-testid="dictation" data-phase={phase}>
  {#if inline}
    <div class="record-note" role="group" aria-label={strings.speech.recordingNote} data-testid="voice-recorder">
      <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.speech.discard} aria-label={strings.speech.discard} onclick={discard}><Trash2 size={18} /></button>
      <span class="dot" aria-hidden="true"></span>
      <span class="wave"><DictationSpectrum {analyser} mode={phase === 'recording' ? 'live' : 'busy'} /></span>
      <span class="duration">{clock}</span>
      <button type="button" class="finish" data-testid="recording-finish" aria-label={strings.speech.stopNote} title={strings.speech.stopNote} disabled={busy} onclick={() => void stop()}>
        {#if busy}<LoaderCircle size={16} class="spinner" />{:else}<Square size={13} fill="currentColor" />{/if}
      </button>
    </div>
  {:else}
  <button type="button" class="icon-button microphone" class:listening={phase === 'recording'} class:busy bind:this={microphone}
    data-testid={phase === 'recording' ? 'dictation-stop' : 'dictation-start'}
    title={blocked ? strings.speech.linux : phase === 'recording' && !noteMode ? `${label} · ${engine === 'local' ? strings.speech.private : strings.speech.cloud}` : label}
    aria-label={blocked ? strings.speech.linux : label} aria-pressed={phase === 'recording'} data-mode={noteMode ? 'note' : 'dictation'}
    disabled={blocked || store.connectionShown !== 'ready' || busy || (checking && phase === 'idle')}
    onclick={() => { if (phase === 'recording') void stop(); else { cancel(); void start(); } }}>
    {#if phase === 'recording'}<Check size={16} strokeWidth={2.25} />
    {:else if busy}<LoaderCircle size={16} class="spinner" />
    {:else if noteMode}<AudioLines size={16} strokeWidth={1.75} />
    {:else}<Mic size={16} strokeWidth={1.75} />{/if}
  </button>
  <span class="sr-only" role="status">{phase === 'opening' ? strings.speech.opening : phase === 'recording' ? (noteMode ? strings.speech.recordingNote : strings.speech.listening) : phase === 'transcribing' ? strings.speech.transcribing : ''}</span>
  {/if}
  {#if panel.shown && !noteMode}
    <div class="panel" class:recording={phase === 'recording'} class:closing={panel.closing} class:failed={phase === 'error'} role="group" aria-label={strings.speech.heading} data-testid="dictation-panel"
      use:panel.attach use:floating={{ anchor: () => microphone?.closest<HTMLElement>('.composer') ?? microphone ?? null, placement: 'bottom', floor: () => microphone?.closest<HTMLElement>('.thread-chat') ?? null, align: 'end', sheet: false }} onanimationend={panel.end}>
      {#if holding}
        <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.speech.discard} aria-label={strings.speech.discard} onclick={discard}><Trash2 size={15} strokeWidth={1.75} /></button>
      {:else}
        <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.common.cancel} aria-label={strings.common.cancel} onclick={discard}><X size={15} /></button>
      {/if}
      {#if phase === 'recording'}<span class="dot" aria-hidden="true"></span>{/if}
      <span class="wave"><DictationSpectrum {analyser} mode={phase === 'recording' ? 'live' : phase === 'error' || phase === 'idle' ? 'still' : 'busy'} /></span>
      {#if holding}<span class="duration ui-label">{clock}</span>{/if}
      {#if phase === 'error' && audio}<button type="button" class="icon ghost" data-testid="dictation-retry" title={strings.speech.retry} aria-label={strings.speech.retry} onclick={() => void transcribe()}><RotateCcw size={15} /></button>{/if}
      {#if phase === 'error' && needsSetup && store.owner}<button type="button" class="icon ghost" title={strings.speech.heading} aria-label={strings.speech.heading} onclick={() => store.showSettings('voice')}><Settings2 size={15} /></button>{/if}
    </div>
  {/if}
</div>

<style>
  .dictation { display: flex; align-items: center; flex: none; }
  /* The shared icon button (app.css), its box as large as its target so the row keeps its place. */
  .microphone { flex: none; margin: calc((var(--icon-button-target) - var(--icon-button)) / 2); }
  /* Same face and place as the attach button beside it, for a note as for dictation; while it records it is the Finish button, tinted. */
  .microphone { transition: background var(--dur-2), color var(--dur-2), border-color var(--dur-2), box-shadow var(--dur-2); }
  .microphone.listening { color: var(--color-foreground); background: var(--color-active); border-color: var(--color-muted-foreground); }
  .microphone.busy:disabled { opacity: 1; color: var(--color-accent); }
  .panel {
    z-index: 40; display: flex; align-items: center; gap: 4px;
    padding: 4px 10px 4px 4px;
    background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-full);
    box-shadow: var(--shadow-overlay);
    animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }
  .panel.closing { animation-name: pop-out; pointer-events: none; }
  .panel.failed { border-color: color-mix(in oklch, var(--color-danger) 45%, var(--color-border)); }
  .panel button { flex: none; width: var(--control-sm); height: var(--control-sm); border-radius: var(--radius-full); color: var(--color-muted-foreground); }
  .panel .discard:hover { color: var(--color-danger); background: color-mix(in oklch, var(--color-danger) 14%, transparent); }
  .panel.recording { padding-right: 4px; max-width: calc(100vw - 24px); }
  .dot { width: 7px; height: 7px; border-radius: var(--radius-full); background: var(--color-danger); }
  .dictation:has(.record-note) { flex: 1; min-width: 0; }
  .record-note { display: flex; flex: 1; min-width: 0; gap: 10px; align-items: center; padding: 4px 0; }
  .record-note button { flex: none; width: var(--control); height: var(--control); border-radius: var(--radius-full); padding: 0; }
  .record-note .finish { background: var(--primary-fill); color: var(--primary-ink); border: none; }
  .record-note .discard:hover { color: var(--color-danger); }
  .record-note .wave { flex: 1; height: 28px; margin: 0; }
  .record-note .duration { font-size: var(--text-sm); color: var(--color-foreground); }
  .panel.recording .duration { color: var(--color-foreground); font-size: var(--text-sm); }
  .wave { min-width: 0; display: block; width: 140px; height: 22px; margin: 0 4px; }
  .duration { min-width: 3.4ch; font-size: var(--text-xs); font-variant-numeric: tabular-nums; color: var(--color-muted-foreground); text-align: right; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  :global(.dictation .spinner) { animation: spin 1s linear infinite var(--loops); }
  @keyframes spin { to { transform: rotate(360deg); } }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .panel button { width: var(--touch-target); height: var(--touch-target); }
    .wave { width: 150px; height: 26px; }
  }
  @media (prefers-reduced-motion: reduce) { :global(.dictation .spinner) { animation: none; } }
</style>
