<script lang="ts">
  import { onMount } from 'svelte';
  import { Pause, Play } from '@lucide/svelte';
  import type { Attachment, Message } from '@boite/contracts';
  import { attachmentSource } from '../lib/attachments';
  import { decodeBase64 } from '../lib/attachment-save';
  import { strings } from '../lib/strings';
  import { noteLength } from '../lib/voice-note-length';

  type SentFile = Extract<Message['parts'][number], { type: 'file' }>;
  let { attachment, load }: { attachment: Attachment | SentFile; load?: () => Promise<string | null> } = $props();
  let player = $state<HTMLAudioElement>();
  let playing = $state(false);
  let loading = $state(false);
  let failed = $state(false);
  let elapsed = $state(0);
  let decoded = $state(0);
  const duration = $derived(Number.isFinite(decoded) && decoded > 0 ? decoded : noteLength(attachment) ?? 0);
  function clock(seconds: number) {
    return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0');
  }
  const total = $derived(clock(Math.max(1, Math.round(duration))));
  const time = $derived(playing || elapsed > 0 ? clock(Math.floor(elapsed)) + ' / ' + total : total);

  let url: string | undefined;
  let gone = false;
  function setSource(audio: HTMLAudioElement, data: string) {
    const source = 'kind' in attachment ? attachmentSource(attachment) : undefined;
    url = URL.createObjectURL(source ?? new Blob([decodeBase64(data)], { type: attachment.mimeType }));
    audio.src = url;
  }

  // Loading a deferred part replaces its data in place. Keep the player alive across that update.
  onMount(() => {
    const audio = player!;
    if (!load) {
      try { setSource(audio, attachment.data); }
      catch { failed = true; }
    }
    return () => { gone = true; if (url) { audio.pause(); URL.revokeObjectURL(url); } };
  });

  async function toggle() {
    const audio = player;
    if (!audio || loading) return;
    if (playing) { audio.pause(); return; }
    loading = true;
    try {
      if (!url) {
        const data = await load?.();
        if (gone) return;
        if (!data) { failed = true; return; }
        setSource(audio, data);
      }
      await audio.play();
    } catch { failed = true; }
    finally { loading = false; }
  }
</script>

<audio bind:this={player} preload="metadata"
  onplaying={() => playing = true} onpause={() => playing = false}
  onended={() => { playing = false; elapsed = 0; }}
  ontimeupdate={() => elapsed = player?.currentTime ?? 0}
  ondurationchange={() => decoded = player?.duration ?? 0}
  onerror={() => failed = true}></audio>
<button type="button" class="listen" data-testid="voice-note-play" onclick={toggle}
  aria-label={failed ? strings.speech.playFailed : playing ? strings.speech.pauseNote : strings.speech.playNote} disabled={failed || loading}>
  <span class="glyph">
    {#if playing}<Pause size={14} fill="currentColor" />{:else}<Play size={14} fill="currentColor" />{/if}
  </span>
  <span class="note">
    {failed ? strings.speech.playFailed : strings.speech.note}
    {#if !failed}
      <span class="time">{time}
        {#if Number.isFinite(duration) && duration > 0}
          <span class="track" aria-hidden="true"><span style:width={Math.min(100, 100 * elapsed / duration) + '%'}></span></span>
        {/if}
      </span>
    {/if}
  </span>
</button>

<style>
  .listen {
    display: flex; flex: 1; align-items: center; gap: 8px; min-width: 0; height: 100%; min-height: 40px; padding: 0;
    background: transparent; border: 0; box-shadow: none; text-align: left;
  }
  .glyph {
    display: grid; place-items: center; flex: none; width: 30px; height: 30px;
    border-radius: var(--radius-full); color: var(--primary-ink); background: var(--primary-fill);
  }
  .note { flex: 1; min-width: 0; color: var(--color-foreground); font-size: var(--text-xs); font-weight: normal; }
  .time { white-space: nowrap; display: flex; align-items: center; gap: 6px; font-variant-numeric: tabular-nums; color: var(--color-muted-foreground); }
  .track { flex: 1; height: 4px; background: var(--color-border); border-radius: var(--radius-full); overflow: hidden; }
  .track span { display: block; height: 100%; background: var(--color-accent); }
</style>
