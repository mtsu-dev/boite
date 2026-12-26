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
  import { SpeechRecorder, audioBase64, fetchCaptureScript, microphoneError } from '../lib/speech-recorder';
  import { whenIdle } from '../lib/idle';
  import { SpeechPreview } from '../lib/speech-preview';
  import { SpeechStream } from '../lib/speech-stream';
  import { fill, strings } from '../lib/strings';
  import { activeLocale } from '../lib/i18n.svelte';
  import { voice } from '../lib/voice-prefs.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { linuxShell } from '../lib/shell-platform';
  let { store, choice = null, onfiles, ontext, onbusy, onpreview }: { store: Store; choice?: Choice | null; onfiles?: (files: File[]) => void; ontext: (text: string) => void; onbusy: (busy: boolean) => void; onpreview: (text: string, status: string, error: boolean) => void } = $props();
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
  let requestId: string | null = null;
  let generation = 0;
  let revision = '';
  let disposed = false;
  let client: Client | null = null;
  let preview: SpeechPreview | null = null;
  let stream: SpeechStream | null = null;
  let previewText = '';
  /** The language a preview heard, sent with the final request so the engine skips its detection. */
  let heard: string | undefined;
  let previewTimer: ReturnType<typeof setInterval> | null = null;
  function stopPreview() {
    if (previewTimer) clearInterval(previewTimer);
    previewTimer = null;
    const pending = preview?.stop(); preview = null;
    return pending;
  }
  function cancel() {
    generation++;
    void stopPreview();
    void stream?.stop(); stream = null;
    note?.dispose(); note = null; recordingNote = false;
    recorder?.dispose(); recorder = null; audio = null; analyser = null;
    if (requestId && client) void client.call('speech.cancel', { requestId }).catch(() => {});
    requestId = null; phase = 'idle'; onbusy(false); onpreview('', '', false);
  }
  onDestroy(() => { disposed = true; cancel(); });
  onMount(() => whenIdle(fetchCaptureScript));
  // Never a microphone open under another page.
  $effect(() => { if (store.page === 'settings' && untrack(() => phase === 'recording' || phase === 'opening')) untrack(cancel); });
  function fail(cause: unknown) { error = microphoneError(cause); phase = 'error'; analyser = null; onbusy(false); onpreview(previewText, error, true); }
  async function start() {
    client = store.client;
    if (!client) return;
    const run = ++generation;
    error = ''; needsSetup = false; audio = null; seconds = 0; analyser = null; previewText = ''; heard = undefined;
    phase = 'opening'; onbusy(true);
    recordingNote = !!format;
    if (!recordingNote) onpreview('', strings.speech.opening, false);
    if (format) {
      const capture = note = new VoiceNote(format);
      try {
        let ended = false;
        await capture.start(elapsed => { seconds = elapsed; }, () => {
          ended = true;
          if (run === generation && phase === 'recording') void stop();
        }, voice.current.microphoneId);
        if (run !== generation || disposed) { capture.dispose(); return; }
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
      const captureStarted = capture.start((_value, elapsed) => { seconds = elapsed; }, () => { captureEnded = true; if (phase === 'recording') void stop(); }, voice.current.microphoneId);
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
      onpreview('', strings.speech.listening, false);
      const onLiveText = (text: string) => {
        if (run !== generation || disposed || phase !== 'recording') return;
        previewText = text; onpreview(text, strings.speech.live, false);
      };
      const onLiveError = (cause: unknown) => {
        if (run === generation && !disposed && phase === 'recording') onpreview(previewText, `${strings.speech.previewFailed} ${microphoneError(cause)}`, true);
      };
      if (status.streaming) {
        stream = new SpeechStream(client, revision, onLiveText, onLiveError);
        previewTimer = setInterval(() => stream?.update(() => capture.takeChunk()), 400);
      } else {
        preview = new SpeechPreview(client, revision, onLiveText, onLiveError);
        const interval = Math.max(1000, status.previewIntervalMs ?? 2500);
        previewTimer = setInterval(() => preview?.update(() => capture.snapshot(interval <= 1000 ? 4 : 12)), interval);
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
    onpreview(previewText, strings.speech.transcribing, false);
    const lastPreview = preview;
    const drained = stopPreview();
    const liveStream = stream;
    try {
      const recording = await recorder.stop(); await drained;
      if (run !== generation || disposed) { await liveStream?.stop(); return; }
      audio = recording; heard = lastPreview?.language;
      if (liveStream) {
        const text = await liveStream.finish(recording);
        if (run !== generation || disposed) return;
        if (!text.trim()) throw new Error(strings.speech.silence);
        ontext(text); audio = null; phase = 'idle'; onbusy(false); onpreview('', '', false);
      } else await transcribe();
    }
    catch (cause) { await liveStream?.stop(); if (run === generation && !disposed) fail(cause); }
    finally { if (stream === liveStream) stream = null; }
  }
  async function transcribe() {
    if (!audio || !client) return;
    const run = generation;
    phase = 'transcribing'; onbusy(true);
    onpreview(previewText, strings.speech.transcribing, false);
    try {
      requestId = secureId();
      const result = await client.call('speech.transcribe', { requestId, revision, audio: audioBase64(audio), appLanguage: activeLocale(), ...(heard ? { language: heard } : {}) });
      if (run !== generation || disposed) return;
      if (!result.text.trim()) throw new Error(strings.speech.silence);
      ontext(result.text); audio = null; phase = 'idle'; onbusy(false); onpreview('', '', false);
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
   * Nothing in the composer moves while it runs, and the menu never covers the
   * draft or the live transcript.
   */
  const inline = $derived(recordingNote && holding);
  const panel = new Closing();
  $effect(() => { if (phase === 'idle' || noteMode) panel.hide(); else panel.show(); });
  function keydown(event: KeyboardEvent) {
    // Under Settings the dictation is out of sight: the key is not for it.
    if (store.page !== 'settings' && phase !== 'idle' && event.key === 'Escape') { event.preventDefault(); event.stopImmediatePropagation(); cancel(); }
  }
</script>

<svelte:window onkeydowncapture={keydown} onpagehide={cancel} />
<svelte:document onvisibilitychange={() => { if (document.hidden && (phase === 'recording' || phase === 'opening')) cancel(); }} />

<div class="dictation" data-testid="dictation" data-phase={phase}>
  {#if inline}
    <div class="record-note" role="group" aria-label={strings.speech.recordingNote} data-testid="voice-recorder">
      <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.speech.discard} aria-label={strings.speech.discard} onclick={cancel}><Trash2 size={18} /></button>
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
  {#if phase === 'recording'}<span class="sr-only">{noteMode ? strings.speech.recordingNote : strings.speech.listening}</span>{/if}
  {/if}
  {#if panel.shown && !noteMode}
    <div class="panel" class:recording={phase === 'recording'} class:closing={panel.closing} class:failed={phase === 'error'} role="group" aria-label={strings.speech.heading} data-testid="dictation-panel"
      use:panel.attach use:floating={{ anchor: () => microphone?.closest<HTMLElement>('.composer') ?? microphone ?? null, placement: 'bottom', floor: () => microphone?.closest<HTMLElement>('.thread-chat') ?? null, align: 'end', sheet: false }} onanimationend={panel.end}>
      {#if holding}
        <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.speech.discard} aria-label={strings.speech.discard} onclick={cancel}><Trash2 size={15} strokeWidth={1.75} /></button>
      {:else}
        <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.common.cancel} aria-label={strings.common.cancel} onclick={cancel}><X size={15} /></button>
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
