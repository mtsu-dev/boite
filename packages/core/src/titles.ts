/*
 * What a thread is called. A client sends the first line of the first prompt
 * on `threads.create`; after the first turn the agent's driver may say it
 * better (`Driver.title`), and `threads.retitle` asks again on demand. The
 * two cuts below are the whole vocabulary: one for a prompt, one for what an
 * agent answered, each bounded so a sidebar row never carries a paragraph.
 */

import type { Message } from '@boite/contracts';
import type { TitleContext } from './drivers/types.ts';

/** What a title from a prompt is cut to, the same width a client uses on create. */
const PROMPT_TITLE_MAX = 60;
/**
 * What an agent's answer is cut to. The model is asked for under 40
 * characters, one sidebar line; this is the bound when it writes more.
 */
const AGENT_TITLE_MAX = 60;
/** How much of the prompt and the answer an agent is shown to write the title. */
const TITLE_INPUT_MAX = 2000;

/** The text parts of a message, joined. Images, tools and thinking are not words. */
export function textOf(message: Message): string {
  return message.parts
    .map((part) => (part.type === 'text' ? part.text : ''))
    .join('')
    .trim();
}

/**
 * The first line of a prompt, cut at a word when it runs past the width, and
 * then marked `...` so a cut title never reads as the whole sentence.
 * Empty when the prompt has no word: the caller keeps the title it had.
 */
export function titleFromPrompt(prompt: string, max = PROMPT_TITLE_MAX): string {
  const line = prompt
    .split('\n')
    .map((candidate) => candidate.replace(/^\s*#+\s*/, '').trim())
    .find((candidate) => candidate.length > 0);
  if (line === undefined) return '';
  if (line.length <= max) return line;
  const cut = line.slice(0, max);
  const atWord = cut.lastIndexOf(' ');
  return `${(atWord > max / 2 ? cut.slice(0, atWord) : cut).trimEnd()}...`;
}

/**
 * An agent's answer as a title: the first line, quotes and a closing period
 * taken off, cut at a word. Null when nothing is left, so the caller falls
 * back instead of saving an empty title.
 */
export function cleanAgentTitle(answer: string, max = AGENT_TITLE_MAX): string | null {
  const line = answer
    .split('\n')
    .map((candidate) => candidate.trim())
    .find((candidate) => candidate.length > 0);
  if (line === undefined || /^(?:`{3,}|~{3,})/.test(line)) return null;
  const unquoted = line
    .replace(/^(?:title:\s*)/i, '')
    .replace(/^["'“‘`*_]+|["'”’`*_]+$/g, '')
    .replace(/[.]+$/, '')
    .trim();
  if (unquoted.length === 0) return null;
  if (unquoted.length <= max) return unquoted;
  const cut = unquoted.slice(0, max);
  const atWord = cut.lastIndexOf(' ');
  return (atWord > max / 2 ? cut.slice(0, atWord) : cut).trimEnd();
}

export function titleInput(ctx: TitleContext): string {
  return ctx.translateNote ? ctx.prompt : titleRequest(ctx.prompt, ctx.answer, ctx.initial, ctx.nameBranch);
}

/** The prompt an agent is asked with: the exchange, bounded, and one instruction. */
export function titleRequest(prompt: string, answer: string, initial = false, nameBranch = false): string {
  const user = limitTitleInput(prompt);
  const assistant = limitTitleInput(answer);
  return [
    'Title the user\'s subject and goal in 2 to 6 words, under 40 characters, in their language. No quotes, emoji or final period. Use the assistant only to identify an unnamed subject.',
    nameBranch
      ? 'Return JSON: title (string), needsRefinement (boolean), branch (string). Branch: 2 to 5 lowercase English task words joined by hyphens, max 40 characters, no prefix or other punctuation.'
      : 'Return JSON with keys title (string) and needsRefinement (boolean).',
    initial
      ? 'Set needsRefinement to true only when the subject is still unknown, e.g. "fix this", an unresolved link or an unexplained attachment. Otherwise set it to false.'
      : 'Use the answer to resolve a vague subject. Set needsRefinement to false.',
    '',
    '<user>',
    user,
    '</user>',
    '',
    '<assistant>',
    assistant.length > 0 ? assistant : '(no text)',
    '</assistant>',
  ].join('\n');
}

/** Keep the original subject and final constraints or findings when an exchange exceeds the title budget. */
function limitTitleInput(text: string): string {
  if (text.length <= TITLE_INPUT_MAX) return text;
  const marker = '\n[cut]\n';
  const half = Math.floor((TITLE_INPUT_MAX - marker.length) / 2);
  return text.slice(0, half) + marker + text.slice(-(TITLE_INPUT_MAX - marker.length - half));
}

/** Structured answers carry the refinement decision; older hooks may still return a plain title. */
export function parseAgentTitle(raw: string): { title: string; needsRefinement: boolean } | null {
  const text = titleResponse(raw);
  if (text === null) return null;
  if (!text.startsWith('{')) {
    const title = cleanAgentTitle(text);
    return title === null ? null : { title, needsRefinement: false };
  }
  try {
    const value: unknown = JSON.parse(text);
    if (value === null || typeof value !== 'object' || !('title' in value) || typeof value.title !== 'string') return null;
    if ('needsRefinement' in value && typeof value.needsRefinement !== 'boolean') return null;
    const title = cleanAgentTitle(value.title);
    return title === null ? null : { title, needsRefinement: 'needsRefinement' in value && value.needsRefinement === true };
  } catch {
    return null;
  }
}

/** Extract a complete response block even with surrounding prose; reject unsupported or unfinished fences. */
function titleResponse(raw: string): string | null {
  const text = raw.trim();
  if (!/^[ \t]*(?:`{3,}|~{3,})/m.test(text)) return text;
  const block = text.match(/^[ \t]*(`{3,}|~{3,})(?:json)?[ \t]*\r?\n([\s\S]*?)\r?\n[ \t]*\1[ \t]*\r?$/im);
  return block?.[2]?.trim() ?? null;
}

/** A branch is optional: invalid model output leaves the temporary branch intact. */
export function cleanAgentBranch(answer: string): string | null {
  const text = titleResponse(answer);
  if (text === null) return null;
  let slug: unknown;
  if (text.startsWith('{')) {
    try { slug = (JSON.parse(text) as { branch?: unknown } | null)?.branch; } catch { return null; }
  } else {
    slug = text.split('\n').map(line => line.trim()).find(line => /^Branch:/i.test(line))?.slice(7).trim();
  }
  return typeof slug === 'string' && slug.length <= 40 && /^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(slug) ? slug : null;
}
