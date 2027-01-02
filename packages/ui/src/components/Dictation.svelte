<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { AudioLines, Square, Check, Mic, LoaderCircle, Trash2 } from '@lucide/svelte';
  import { Closing } from '../lib/closing.svelte';
  import { Dictation } from '../lib/dictation.svelte';
  import { dictations } from '../lib/dictations.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { whenIdle } from '../lib/idle';
  import { chatCovers } from '../lib/keep-screen-on.svelte';
  import { linuxShell } from '../lib/shell-platform';
  import { fetchCaptureScript } from '../lib/speech-recorder';
  import { clock } from '../lib/spoken-clock';
  import type { SpokenBox } from '../lib/spoken-words';
  import type { Choice, Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import { recordingFormat, type RecordingFormat } from '../lib/voice-note';
  import { voice } from '../lib/voice-prefs.svelte';
  import DictationPanel from './DictationPanel.svelte';
  import DictationSpectrum from './DictationSpectrum.svelte';
  let { store, name = '', choice = null, filesInto, box, onbusy, onerror }: {
    store: Store;
    /** What names the message box (`boxName`): a dictation goes on in it when another one is in view. */
    name?: string;
    choice?: Choice | null;
    /** Takes files for the box as it is now, whenever they come. */
    filesInto?: () => (files: File[]) => void;
    /** The message box as it is now: the words go in it while they are spoken. */
    box: () => SpokenBox;
    onbusy: (busy: boolean) => void;
    /** What went wrong, for the composer to say; empty once it no longer holds. */
    onerror: (error: string) => void;
  } = $props();
  const mine = $derived(dictations.of(store, name));
  /** That of another box shows here too: a person sees that they are heard. */
  const drawn = $derived(dictations.covered ? null : dictations.open ?? mine ?? dictations.latest);
  const phase = $derived(mine?.phase ?? 'idle');
  $effect(() => onbusy(mine?.busy ?? false));
  $effect(() => onerror(mine ? mine.error || mine.trouble : ''));
  onDestroy(() => { onbusy(false); onerror(''); });
  onMount(() => {
    dictations.boxes++;
    const idle = whenIdle(fetchCaptureScript);
    return () => { dictations.boxes--; idle?.(); };
  });
  let format = $state<RecordingFormat | null>(null);
  let checking = $state(false);
  // A probe may finish after the picker first shows this choice. Ask again when its catalog changes.
  const offered = $derived(choice ? store.modelOf(choice)?.media?.join(',') : undefined);
  $effect(() => {
    const target = store.client;
    void offered;
    format = null;
    checking = false;
    // Raw audio off, or a build without the experiment: every model gets the transcript, so there is nothing to ask.
    if (!experimentOn('raw-audio') || !voice.current.rawAudio || !target || !choice?.model || !filesInto || store.connection !== 'ready') return;
    const { providerId, accountId, model } = choice;
    let current = true;
    checking = true;
    void target.call('drafts.media', { providerId, accountId, model }).then(media => {
      if (current) format = recordingFormat(media.audio ?? []);
    }, () => { /* An older host only offers dictation. */ }).finally(() => { if (current) checking = false; });
    return () => { current = false; };
  });
  function press() {
    if (mine?.phase === 'recording') void mine.finish();
    else if (store.client) Dictation.begin({ store, of: name, box: box(), note: format, attach: filesInto?.() ?? (() => {}) });
  }
  const busy = $derived(phase === 'opening' || phase === 'transcribing');
  const noteMode = $derived(mine ? mine.note : !!format);
  const label = $derived(phase === 'recording' ? (noteMode ? strings.speech.stopNote : strings.speech.stop)
    : (noteMode ? strings.speech.startNote : strings.speech.start));
  let microphone = $state<HTMLButtonElement>();
  /** The Linux app's webview grants no microphone: the button says so instead of opening a panel that can only fail. */
  const blocked = linuxShell();
  const inline = $derived(!!mine?.note && mine.busy);
  /** The menu keeps what it showed while it leaves. */
  let shown = $state.raw<Dictation | null>(null);
  const panel = new Closing();
  $effect(() => {
    if (!drawn || (drawn === mine && mine.note)) { panel.hide(); return; }
    shown = drawn;
    panel.show();
  });
  function keydown(event: KeyboardEvent) {
    // Under Settings, the panel or a picture the dictation is out of sight: the key is for what is over it.
    if (!mine || dictations.covered || store.page === 'settings' || chatCovers.open > 0 || event.key !== 'Escape') return;
    event.preventDefault(); event.stopImmediatePropagation(); mine.discard();
  }
</script>

<svelte:window onkeydowncapture={keydown} />

<div class="dictation" data-testid="dictation" data-phase={phase}>
  {#if inline && mine}
    <div class="record-note" role="group" aria-label={strings.speech.recordingNote} data-testid="voice-recorder">
      <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.speech.discard} aria-label={strings.speech.discard} onclick={() => mine.discard()}><Trash2 size={18} /></button>
      <span class="dot" aria-hidden="true"></span>
      <span class="wave"><DictationSpectrum analyser={mine.analyser} mode={phase === 'recording' ? 'live' : 'busy'} /></span>
      <span class="duration">{clock(mine.seconds)}</span>
      <button type="button" class="finish" data-testid="recording-finish" aria-label={strings.speech.stopNote} title={strings.speech.stopNote} disabled={busy} onclick={press}>
        {#if busy}<LoaderCircle size={16} class="spinner" />{:else}<Square size={13} fill="currentColor" />{/if}
      </button>
    </div>
  {:else}
  <button type="button" class="icon-button microphone" class:listening={phase === 'recording'} class:busy bind:this={microphone}
    data-testid={phase === 'recording' ? 'dictation-stop' : 'dictation-start'}
    title={blocked ? strings.speech.linux : phase === 'recording' && !noteMode ? `${label} · ${mine?.engine === 'local' ? strings.speech.private : strings.speech.cloud}` : label}
    aria-label={blocked ? strings.speech.linux : label} aria-pressed={phase === 'recording'} data-mode={noteMode ? 'note' : 'dictation'}
    disabled={blocked || store.connectionShown !== 'ready' || busy || (checking && phase === 'idle')}
    onclick={press}>
    {#if phase === 'recording'}<Check size={16} strokeWidth={2.25} />
    {:else if busy}<LoaderCircle size={16} class="spinner" />
    {:else if noteMode}<AudioLines size={16} strokeWidth={1.75} />
    {:else}<Mic size={16} strokeWidth={1.75} />{/if}
  </button>
  <span class="sr-only" role="status">{phase === 'opening' ? strings.speech.opening : phase === 'recording' ? (noteMode ? strings.speech.recordingNote : strings.speech.listening) : phase === 'transcribing' ? strings.speech.transcribing : ''}</span>
  {/if}
  {#if panel.shown && shown}
    {#key shown}
      <DictationPanel one={shown} anchor={() => microphone?.closest<HTMLElement>('.composer') ?? microphone ?? null} elsewhere={shown !== mine && shown === drawn} covered={chatCovers.open > 0}
        closing={panel.closing} attach={panel.attach} onanimationend={panel.end} />
    {/key}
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
  .dictation:has(.record-note) { flex: 1; min-width: 0; }
  .record-note { display: flex; flex: 1; min-width: 0; gap: 10px; align-items: center; padding: 4px 0; }
  .record-note button { flex: none; width: var(--control); height: var(--control); border-radius: var(--radius-full); padding: 0; }
  .record-note .finish { background: var(--primary-fill); color: var(--primary-ink); border: none; }
  .record-note .discard:hover { color: var(--color-danger); }
  .record-note .wave { flex: 1; height: 28px; margin: 0; }
  .record-note .duration { font-size: var(--text-sm); color: var(--color-foreground); }
  .wave { min-width: 0; display: block; }
  .duration { min-width: 3.4ch; font-variant-numeric: tabular-nums; text-align: right; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  :global(.dictation .spinner) { animation: spin 1s linear infinite var(--loops); }
  @keyframes spin { to { transform: rotate(360deg); } }
  @media (prefers-reduced-motion: reduce) { :global(.dictation .spinner) { animation: none; } }
</style>
