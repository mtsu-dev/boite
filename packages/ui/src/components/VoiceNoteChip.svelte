<script lang="ts">
  import { Pause, Play } from '@lucide/svelte';
  import type { Attachment } from '@boite/contracts';
  import { attachmentSource } from '../lib/attachments';
  import { decodeBase64 } from '../lib/attachment-save';
  import { strings } from '../lib/strings';

  let { attachment }: { attachment: Attachment } = $props();
  let player = $state<HTMLAudioElement>();
  let playing = $state(false);
  let failed = $state(false);
  let elapsed = $state(0);
  let duration = $state(0);
  const position = $derived(!playing && elapsed === 0 && Number.isFinite(duration) ? duration : elapsed);
  const time = $derived(Math.floor(position / 60) + ':' + String(Math.floor(position % 60)).padStart(2, '0'));
  // The desktop media policy allows blob URLs. Reuse the captured file while it is still here.
  $effect(() => {
    const audio = player;
    if (!audio) return;
    let url: string;
    try {
      const file = attachmentSource(attachment) ?? new Blob([decodeBase64(attachment.data)], { type: attachment.mimeType });
      url = URL.createObjectURL(file);
    } catch { failed = true; return; }
    audio.src = url;
    return () => { audio.pause(); URL.revokeObjectURL(url); };
  });

  function toggle() {
    if (!player) return;
    if (playing) player.pause();
    else void player.play().catch(() => { failed = true; });
  }
</script>

<audio bind:this={player} preload="metadata"
  onplaying={() => playing = true} onpause={() => playing = false}
  onended={() => { playing = false; elapsed = 0; }}
  ontimeupdate={() => elapsed = player?.currentTime ?? 0}
  ondurationchange={() => duration = player?.duration ?? 0}
  onerror={() => failed = true}></audio>
<button type="button" class="listen" data-testid="voice-note-play" onclick={toggle}
  aria-label={failed ? strings.speech.playFailed : playing ? strings.speech.pauseNote : strings.speech.playNote} disabled={failed}>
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
    display: flex; flex: 1; align-items: center; gap: 8px; min-width: 0; height: 100%; padding: 0;
    background: transparent; border: 0; box-shadow: none; text-align: left;
  }
  .glyph {
    display: grid; place-items: center; flex: none; width: 30px; height: 30px;
    border-radius: var(--radius-full); color: var(--primary-ink); background: var(--primary-fill);
  }
  .note { flex: 1; min-width: 0; color: var(--color-foreground); font-size: var(--text-xs); font-weight: normal; }
  .time { display: flex; align-items: center; gap: 6px; font-variant-numeric: tabular-nums; color: var(--color-muted-foreground); }
  .track { flex: 1; height: 4px; background: var(--color-border); border-radius: var(--radius-full); overflow: hidden; }
  .track span { display: block; height: 100%; background: var(--color-accent); }
</style>
