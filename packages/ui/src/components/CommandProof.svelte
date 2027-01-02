<script lang="ts">
  import { ChevronDown, ChevronRight, SquareTerminal } from '@lucide/svelte';
  import type { Message } from '@boite/contracts';
  import { tick } from 'svelte';
  import { copyText } from '../lib/clipboard';
  import { revealProof } from '../lib/find';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import Prose from './Prose.svelte';

  let { proof, store, threadId, views }: {
    proof: { command: string; line: string; note: string };
    store: Store;
    threadId: string;
    views?: readonly Message[];
  } = $props();
  let open = $state(false);
  let copied = $state(false);
  const label = $derived(open ? strings.chat.hideCommand : strings.chat.showCommand);
  const colored = $derived(open ? highlight(proof.command).catch(() => undefined) : undefined);

  function searchable(node: HTMLElement) {
    revealProof.set(node, async () => {
      open = true;
      await colored;
      await tick();
    });
    return { destroy() { revealProof.delete(node); } };
  }

  async function highlight(command: string) {
    const { highlightCode, HIGHLIGHT_LIMIT } = await import('../lib/code-highlight');
    if (command.length > HIGHLIGHT_LIMIT) return;
    const lines = command.split('\n');
    const shell = /\b(?:pwsh|powershell)(?:\.exe)?\b/i.test(lines[0]!) ? 'powershell' : 'bash';
    const colored = await highlightCode(command, shell);
    // Shell wrappers quote the whole script. Color an embedded Python script as code, not a string.
    const python = /\bpython(?:3(?:\.\d+)?)?\s+(?:-\s+)?<<\s*['"]*(\w+)['"]*\s*$/i;
    const start = lines.findIndex(line => python.test(line)) + 1;
    if (!colored || !start) return colored?.join('\n');
    const delimiter = python.exec(lines[start - 1]!)![1];
    const end = lines.findIndex((line, i) => i >= start && line.replace(/['"]?\r?$/, '') === delimiter);
    if (end > start) {
      const body = await highlightCode(lines.slice(start, end).join('\n'), 'python');
      if (body) return [...colored.slice(0, start), ...body, ...colored.slice(end)].join('\n');
    }
    return colored.join('\n');
  }

  async function copy() {
    copied = await copyText(proof.command);
    if (!copied) store.reportError(strings.errors.clipboard, 'minor');
  }
</script>

<div class="proof answer-bubble" use:searchable>
  <div class="result">
    <SquareTerminal size={16} aria-hidden="true" />
    <code class="mono">{proof.line}</code>
    <button type="button" class="ghost small" aria-label={label} aria-expanded={open} onclick={() => { open = !open; copied = false; }}>
      <span>{label}</span>
      {#if open}<ChevronDown size={16} />{:else}<ChevronRight size={16} />{/if}
    </button>
  </div>
  <Prose text={proof.note} {store} {threadId} {views} />
  {#if open}
    <div class="command">
      <button type="button" class="ghost small" onclick={copy} onblur={() => copied = false} onpointerleave={() => copied = false}>
        {copied ? strings.chat.copied : strings.common.copy}
      </button>
      <!-- Only escaped token spans from highlightCode reach the HTML sink. -->
      <pre class="code-syntax"><code class="mono">{#await colored}{proof.command}{:then html}{#if html}{@html html}{:else}{proof.command}{/if}{/await}</code></pre>
    </div>
  {/if}
</div>

<style>
  .proof { width: auto; }
  .result { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center; gap: 8px; color: var(--color-accent-text); margin-bottom: 4px; }
  .result code { color: var(--color-foreground); overflow-wrap: anywhere; white-space: pre-wrap; }
  .command { margin-top: 10px; background: var(--color-surface); border-radius: var(--radius-sm); border: 1px solid var(--color-border); }
  .command button { display: flex; margin: 2px 2px 0 auto; }
  pre { margin: 0; padding: 0 12px 12px; overflow: auto; max-height: 45dvh; font-size: var(--text-sm); line-height: 1.6; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .result span { display: none; }
    .result button { width: var(--control); height: var(--control); margin: -6px; }
    pre { max-height: 24dvh; white-space: pre-wrap; overflow-wrap: anywhere; }
  }
</style>
