import type { ToolDocument, ToolStatus } from '@boite/contracts';

/** What a Claude turn keeps of each tool call and API block while it reads the stream. */

export interface ToolEntry {
  index: number;
  name: string;
  input: unknown;
  /** The JSON of `input` while the model types it; null once the parsed input has landed. */
  inputText: string | null;
  output: string | null;
  status: ToolStatus;
  documents: ToolDocument[];
  /** What the CLI's `tool_use_summary` said of the batch this call ran in. */
  summary: string | null;
  /**
   * The call finished and its card was written: `input`, `output` and
   * `documents` live in the stored part only, and a later change patches it.
   */
  released: boolean;
  /**
   * The result's image documents, kept past the release: a call that lands
   * after its result (a replay) writes the card's documents again, its diffs
   * first and these behind them.
   */
  images: ToolDocument[];
}

/** One block of the API message being read: what tells a progress update from reasoning. */
export interface BlockEntry {
  kind: 'thinking' | 'other';
  /** The part a thinking block writes into. */
  index: number | null;
  text: string;
}

/**
 * Claude 5.1 and later write the short line they put ahead of a tool call
 * ("Now I'll check the tests.") as a thinking block, at most one per call,
 * instead of a text block. Older models write it as text.
 */
export function writesProgressAsThinking(model: string | null): boolean {
  const match = model === null ? null : /claude-[a-z]+-(\d+)(?:-(\d{1,2}))?(?!\d)/.exec(model);
  if (match === null) return false;
  const major = Number(match[1]);
  return major > 5 || (major === 5 && Number(match[2] ?? 0) >= 1);
}
