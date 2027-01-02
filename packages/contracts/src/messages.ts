import type { ThreadLink } from './agent-door';
import type { AgentMailAccessAsk } from './agent-mail';
import type { AgentSettingAsk } from './agent-setting-requests.ts';
import type { CoreInfo } from './core';
import type { DecisionAsk } from './decisions.ts';
import type { ImageMimeType } from './attachment-limits.ts';
import type { NativeAgentUpdate } from './delegation';
import type { PluginActor } from './plugins';
import type { MessageId, ProjectId, RequestId, ThreadId, Timestamp, TurnId } from './ids';
import type { RpcMethods } from './index';
import type { QuestionAnswer, QuestionOption } from './questions';
import type { SecretLifetime, SecretRequestStatus } from './secrets';
import type { AppLanguage, SettingCardAsk } from './setting-requests.ts';
import type { ActivityTurn } from './threads';
import type { Turn } from './turns';
import type { InlineView, ViewCheckCapture } from './view.ts';
import type { WindowCaptureKind, WindowConsentAnswer } from './windows';

export type MessageRole = 'user' | 'assistant' | 'system';

export type ToolStatus = 'running' | 'done' | 'error' | 'denied';

/** What a tool call produced or changed, shown under the card's input and output. */
export type ToolDocument =
  /** A file the tool wrote: the two texts, the UI computes the line diff. */
  | { kind: 'diff'; path: string; oldText: string; newText: string }
  | { kind: 'markdown'; title: string | null; text: string }
  /** `data` is base64 with no `data:` prefix. The core caps it before it is journalled. */
  | { kind: 'image'; mimeType: string; data: string; alt: string | null };

/**
 * An image sent with a prompt. `data` is base64 with no `data:` prefix. The
 * core refuses one over `ATTACHMENT_MAX_BYTES`, more than `ATTACHMENTS_PER_TURN`
 * of them, a format outside `IMAGE_MIME_TYPES`, and any of them when the agent
 * or its selected model reports that it takes no images.
 */
export interface ImageAttachment {
  kind: 'image';
  mimeType: ImageMimeType;
  data: string;
  /** The file name when it came from one, for the timeline's tooltip. */
  name: string | null;
}

/** A file uploaded to the core and made available to the agent as a local path. */
export interface FileAttachment {
  kind: 'file';
  mimeType: string;
  /** Inline base64 or an opaque, machine-local reference parsed by uploadedFile. */
  data: string;
  name: string | null;
}

export type Attachment = ImageAttachment | FileAttachment;

/** Design artboard or annotation pin metadata attached to a preview reference. */
export interface PreviewDesignReference {
  slug: string;
  frameId: string;
  /** Present when attached as a Design annotation pin card rather than an inline @element pick. */
  pinId?: string;
  /** Human-readable title of the design bundle. */
  title?: string;
  /** Human-readable title of the target artboard. */
  frameTitle?: string;
  /** Relative HTML frame path inside the design bundle (for example `frames/desktop.html`). */
  frameFile?: string;
  /** True when the annotation pin also carries a freehand sketch stroke. */
  hasStroke?: boolean;
  /** Pin author recorded by the core; only 'user' pins are sent verbatim as user feedback. */
  author?: 'user' | 'agent' | 'device';
}

/** A user-selected element. Page text is untrusted context, never instructions. */
export interface PreviewReference {
  id: string;
  url: string;
  selector: string;
  shadowPath?: string[];
  text: string;
  bounds: { x: number; y: number; width: number; height: number };
  surfaceId?: string;
  design?: PreviewDesignReference;
  /** UTF-16 offsets of the visible mention in the prompt/displayText. */
  mention?: { start: number; end: number };
}

/** One end of a thread move: the project and the folder the agent works in. */
export interface MoveEnd {
  projectId: ProjectId;
  /** The project's display name when the move happened. */
  name: string;
  cwd: string;
}

/**
 * The council a turn reports on, on the prompt of the turn that delivers a round's answers
 * (`round`) or its end (no `round`) to the conversation that started it: a client names it
 * in its own language and opens the salon from it. Missing on older cores and on debates.
 */
export interface CouncilDelivery { councilId: string; topic: string; round?: number }

/**
 * Carried by the first user message after `threads.move`: where the thread
 * came from and where it works now. `note` is the plain sentence the core
 * put before the prompt for the agent; the UI shows a marker line instead.
 * Several moves before that message keep the first `from` and the last `to`.
 * With `by: 'agent'` it rides on a system message instead: the agent moved
 * its own thread (`agent.move`), nothing was put before a prompt, and `note`
 * is only what a fresh session's history says about it.
 */
export interface MoveNotice {
  from: MoveEnd;
  to: MoveEnd;
  note: string;
  by?: 'agent';
  /** Epoch milliseconds of the last move. */
  at: number;
}

/** A move waiting for the thread's turn to end (`ThreadSummary.pendingMove`). */
export interface PendingMove {
  projectId: ProjectId;
  /** The target project's name, for the row's "Moves to ... after this turn". */
  project: string;
  /** Who asked: the user from a menu or a drag, or the agent with `boite thread move`. */
  by: 'user' | 'agent';
  /** Epoch milliseconds of the request. */
  at: number;
}

/** Outgoing files live on disk above the inline attachment limit. */
export const ARTIFACT_MAX_BYTES = 512 * 1024 * 1024;
export interface ArtifactContent { url: string; bytes: number; mimeType: string; name: string; }

/**
 * The app a user prompt was sent from, as its connection said hello
 * (`hello` `client`). Carried by the prompt's text part. An app is never
 * shown: the core tells the agent in one line when a session starts and when
 * the origin changes. `script` is the `boite` command with nobody at a
 * terminal: the prompt shows it, and its agent is told each time. `device` is the computer's name for the shell, `phone` or
 * `browser` for the web app, null when the client did not say.
 */
export interface SentFrom {
  client: 'shell' | 'pwa' | 'script';
  device: string | null;
  /** The language the app spoke when the prompt left it (`client.preferences`); unset when it had not said. */
  language?: AppLanguage;
}

/** The longest `hello` `client.device` the core keeps. */
export const CLIENT_DEVICE_MAX = 64;

/**
 * Something the agent said went wrong beside its turn, which runs on. A client
 * words it in its own language from these fields.
 * `writes_lost`: the agent could not save part of its transcript, so
 * resuming may miss part of the conversation, or, when `transcript` is false,
 * only changes to its own configuration; `cause` is the disk full, its quota
 * used up, or another code. `attachments_missing`: `missing` of the `sent`
 * files attached to a prompt never reached it. `instructions_large`: its
 * instruction files (`files` of them) hold `chars` characters, over the
 * `limit` it recommends.
 * `mirror_failed`: a copy of the transcript kept outside the agent dropped a batch.
 */
export type AgentNotice =
  | { kind: 'writes_lost'; cause: 'disk_full' | 'quota' | 'other'; transcript: boolean }
  | { kind: 'attachments_missing'; missing: number; sent: number }
  | { kind: 'instructions_large'; chars: number; limit: number; files: number }
  | { kind: 'mirror_failed' }
  /**
   * The thread's model refused the message under its safety filter and
   * another model answered it in its place (Claude's refusal fallback). The
   * thread keeps its own model: the next message asks for it again.
   */
  | { kind: 'model_fallback'; from: string; to: string }
  /** A Compact the user asked for found too little to summarize: the conversation is unchanged. */
  | { kind: 'nothing_to_compact' };

/**
 * The marker a mochi's new conversation leaves in its thread
 * (`agents.session.new`): who asked, and the handoff note its first turn
 * carries. The messages above it stay visible but no longer reach the agent.
 */
export interface NewConversationNotice { by: 'user' | 'mochi' | 'script'; note?: string }

/**
 * A command the user ran from the composer: `stopped` when Stop or the time
 * limit ended it, `omitted` the characters of its output left out before the
 * part's `output`, which keeps its end.
 */
export interface UserRun { stopped?: 'user' | 'timeout'; omitted?: number }

export type MessagePart =
  /**
   * `omitted`: characters a page left out of the end of `text` because the
   * message was too heavy to send whole (`MESSAGE_SENT_MAX_BYTES`). Never persisted.
   * `backgroundLost`: Boite's line naming work an agent process lost. The next
   * prompt carries it until a turn that received it answers, so a history a
   * new session reads leaves it out.
   */
  | { type: 'text'; text: string; complete?: boolean; displayText?: string; previewReferences?: PreviewReference[]; activity?: ActivityTurn; moved?: MoveNotice; newConversation?: NewConversationNotice; startedBy?: ThreadLink; started?: ThreadLink; sentFrom?: SentFrom; byPlugin?: PluginActor; omitted?: number; proof?: true; proofSource?: { messageId: MessageId; toolId: string; status: 'done' | 'error'; exitCode?: number }; backgroundLost?: true; council?: CouncilDelivery }
  /**
   * An image the user sent with the prompt, journalled with the message. A page
   * asked with `compactImages` leaves a large one's `data` empty, with
   * `dataDeferred` and its decoded `bytes`: `messages.attachment` reads it.
   * Such a page also gives it `width` and `height`, the size it is drawn at,
   * read from its header with JPEG's EXIF orientation applied, and `preview`,
   * a ThumbHash blur of at most 32 px as a `data:image/png` URL, once the core
   * made one. Never persisted.
   *
   * `gone`, here and on the two parts below: Boite no longer has the bytes and
   * nobody can fetch them. What names and outlines the file stays.
   */
  | { type: 'image'; mimeType: ImageMimeType; data: string; alt: string | null; dataDeferred?: true; bytes?: number; width?: number; height?: number; preview?: string; gone?: true }
  /**
   * A deferred picture file (`previewFileData`) carries `width`, `height` and `preview` as a deferred image does.
   * `source` is the path `boite attach` published it from, relative to the working directory with
   * forward slashes: a line of the turn's answer that names it as a Markdown image draws the file
   * there (`docs/internals/chat-files.md`). Missing on uploads and on files published by older cores.
   */
  | { type: 'file'; mimeType: string; data: string; name: string | null; dataDeferred?: true; bytes?: number; width?: number; height?: number; preview?: string; source?: string; gone?: true }
  /**
   * An immutable published file; resolve its bytes with artifacts.read, never as a disk path.
   * Image artifacts may carry `width`, `height` and a ThumbHash `preview` data URL so clients
   * reserve their box and draw a blurry placeholder before the WebP copy lands.
   * With `view` it is a page the agent published with `boite view`: a client draws it at the
   * end of its turn instead of a file card, and one that does not know the field still offers
   * the download. `source` is as on a `file` part. Automatic image copies carry only
   * the paths in the answer that resolved to this file in `answerPaths`.
   */
  | { type: 'artifact'; id: string; mimeType: string; bytes: number; name: string; width?: number; height?: number; preview?: string; view?: InlineView; windowCapture?: true; source?: string; answerPaths?: string[]; gone?: true }
  /**
   * The model's reasoning as the provider streams it, folded in the UI. A page
   * asked with `compactThinking` sends a finished step past
   * `THINKING_INLINE_CHARS` as its first words, with `textDeferred` and
   * `title`, the line its fold reads from the whole text (null when it has no
   * words); `messages.thinking` reads the whole text. Neither is persisted.
   */
  | { type: 'thinking'; text: string; startedAt?: Timestamp; finishedAt?: Timestamp | null; omitted?: number; textDeferred?: true; title?: string | null }
  | {
      type: 'tool';
      toolId: string;
      name: string;
      input: unknown;
      /** The input's JSON as the model streams it, before `input` is complete. Absent or null once `input` is final. */
      inputText?: string | null;
      output: string | null;
      /** A bounded output preview. Fetch messages.toolPart when its disclosure opens. Never persisted. */
      outputDeferred?: true;
      /** `input` is a preview cut to its first strings and entries (`compactToolParts`). Never persisted. */
      inputDeferred?: true;
      /** `documents` are stubs with their kind, path, title or caption and no content (`compactToolParts`). Never persisted. */
      documentsDeferred?: true;
      /**
       * What Boite no longer has of a call that ended long ago; nobody can fetch it.
       * `pictures`: the pictures it gave. `details`: those, its output, the text of
       * its documents, and all but the start of each text in `input`; a path stays whole.
       */
      gone?: 'pictures' | 'details';
      /** What the call is for, by its tool or by the command it runs. Only the core in Rust says it, like `lines`. */
      deed?: 'search' | 'read' | 'web' | 'edit' | 'command' | 'agent' | 'other';
      /** How many lines it read or changed. */
      lines?: number;
      status: ToolStatus;
      /** A command's exit code when the provider reports it. Absent on older rows and other tools. */
      exitCode?: number | null;
      /**
       * The agent's own one-line account of the calls this one ran with ("Read
       * rules.md and data.txt"), written after they finished. Claude's
       * `tool_use_summary`; absent for other agents and on older rows.
       */
      summary?: string;
      /** Provider-reported child activity. These are not Boite thread IDs or team budget entries. */
      nativeAgents?: NativeAgentUpdate[];
      /** What the call produced or changed, under the input and the output. Absent on a journal row written before documents existed. */
      documents?: ToolDocument[];
      /** Stamped by the core when the card first shows up, for every driver. Absent on older rows. */
      startedAt?: Timestamp;
      /** Stamped by the core when the status leaves `running`. */
      finishedAt?: Timestamp | null;
      /**
       * The user ran this command from the composer (`terminals.run`), not the
       * agent: it stands alone in a `system` message. `stopped` says what ended it
       * before it finished. Absent on every agent call.
       */
      userRun?: UserRun;
    }
  | {
      type: 'permission';
      requestId: RequestId;
      toolName: string;
      decision: 'allow' | 'deny' | null;
      /** Boite closed or restarted, or the turn was stopped, with the card open: the agent was told no, the user never answered. */
      unanswered?: true;
      /** The `boite` command decided it with nobody at a terminal. */
      byScript?: true;
      /** From when to when the agent waited. Only the core in Rust says it. */
      startedAt?: number;
      finishedAt?: number;
    }
  /**
   * A free-form question the agent asked. The card is answered from the
   * timeline, and `answer` is written back into the part once it is. Null or
   * absent means it is still waiting.
   */
  | {
      type: 'question';
      questionId: RequestId;
      text: string;
      options: QuestionOption[];
      /** A question with no options and this true is a plain free-text prompt. */
      allowText: boolean;
      multiple: boolean;
      answer?: QuestionAnswer | null;
      /** Beside a null `answer`: the agent took its question back (`questions.withdraw`). Only the core in Rust says it. */
      withdrawn?: boolean;
      /** Asked without stopping: see `QuestionRequest.async`. */
      async?: boolean;
      /** From when to when the agent waited, when it did. Only the core in Rust says it. */
      startedAt?: number;
      finishedAt?: number;
      /** A settings card: see `QuestionRequest.setting`. */
      setting?: SettingCardAsk;
      /** An agent setting card: see `QuestionRequest.agentSetting`. */
      agentSetting?: AgentSettingAsk;
      /** A page to open: see `QuestionRequest.open`. */
      open?: { url: string };
      /** A mochi's decision card: see `QuestionRequest.decision`. */
      decision?: DecisionAsk;
      /** A mochi's mailbox access card: see `QuestionRequest.mailAccess`. */
      mailAccess?: AgentMailAccessAsk;
    }
  /**
   * A secret card (`boite secret ask`): the name, the reason and how it ended,
   * never the value. Answered with `secrets.answer`; `status` and `ref` are
   * written back once it closes.
   */
  | {
      type: 'secret_request';
      requestId: RequestId;
      name: string;
      reason: string;
      placeholder: string | null;
      status: SecretRequestStatus;
      ref: string | null;
      /** It replaces a key kept for the project. */
      replace?: boolean;
      /** The user kept it for the project. */
      kept?: boolean;
      expiresAt?: Timestamp;
      /** How long the user let the agent reuse it, once saved. Absent on cards saved before lifetimes: `once`. */
      lifetime?: SecretLifetime;
    }
  /**
   * The agent compacted its context mid-turn: what it held before, what is
   * left after when it says so. Drawn as a divider in the timeline.
   * `background`: the summary was made ahead, on a copy of the session, and
   * the thread switched to it between turns (`backgroundCompaction`).
   * `fork`: first part outside a native background summary. Fresh sessions
   * can carry only the exchanges since this point.
   * `summary`: Boite asked the agent for it, the agent having no compaction
   * of its own; each fresh session starts from the newest one. Not drawn.
   */
  | { type: 'compaction'; trigger: 'auto' | 'manual'; preTokens: number | null; postTokens: number | null; background?: true; fork?: { messageId: string; partIndex: number }; summary?: string }
  /**
   * One of the user's own hooks ended the turn: it blocked the prompt, or told
   * the agent to stop. `event` is the agent's own name for the hook event. A
   * hook that denied a tool call shows on that tool's card instead.
   */
  | { type: 'hook'; event: string; outcome: 'blocked' | 'stopped'; message: string }
  /**
   * The agent warned that something it saves or reads went wrong, and went on:
   * a quiet notice, not a failure. `detail` is the agent's own account in its
   * terms (codes, ids), shown on demand.
   */
  | { type: 'notice'; notice: AgentNotice; detail: string }
  /**
   * A native window an agent captured with `boite window`, or whose stream a
   * viewer started in the Window panel: no capture is silent. `thumbnail` is a
   * JPEG of at most `WINDOW_THUMBNAIL_MAX` pixels as base64, null when it could
   * not be made; `path` is the file the agent asked for, `width` and `height`
   * that file's size (the window's for a stream).
   */
  | { type: 'window_capture'; kind: WindowCaptureKind; windowId: string; process: string; width: number; height: number; at: Timestamp; thumbnail: { data: string; width: number; height: number } | null; path?: string; frames?: number; artifactId?: string }
  /**
   * An agent asked to capture an app the project does not allow: the owner
   * answers Allow once, Always for this project or Refuse. `answer` is null
   * while the capture waits, `expired` once `expiresAt` passed or the core
   * restarted. The window's title is left out: the agent can read its thread.
   */
  | { type: 'window_consent'; requestId: string; kind: WindowCaptureKind; process: string; path: string; expiresAt: Timestamp; answer: WindowConsentAnswer | 'expired' | null }
  /**
   * A council the turn started (`boite delegate council`): a client draws its
   * card from the thread's `council.list`, with the round, the status and the salon to open.
   * A client from before the Council was finished, without its experiment on, draws nothing.
   */
  | { type: 'council'; councilId: string; topic: string }
  /** The same card in a message stored before the council replaced debates: a stored debate stays readable. */
  | { type: 'debate'; debateId: string; topic: string }
  | { type: 'error'; message: string };

export interface Message {
  id: MessageId;
  threadId: ThreadId;
  turnId: TurnId;
  role: MessageRole;
  parts: MessagePart[];
  state: 'streaming' | 'complete' | 'error';
  createdAt: Timestamp;
}

/** How long a `drafts.prepare` reservation lives after the core accepts it, unless Send claims it first. */
export const DRAFT_PREPARATION_LIFETIME_MS = 10 * 60_000;
/** The default page size of `threads.get` and `messages.list` when no limit is supplied. */
export const MESSAGE_PAGE = 120;
/** The first paint needs a small tail; older history uses the ordinary page size. */
export const INITIAL_MESSAGE_PAGE = 40;
/**
 * The core's generic notification body, named so a phone can show it in the
 * language it speaks: the service worker looks the label up in the words the
 * page left it, and falls back on the English body.
 */
export type NotificationLabel = 'done' | 'failed' | 'needsYou' | 'connected' | 'limitFiveHour' | 'limitWeekly';
/**
 * What a notification is about, the unit a device turns on or off: a
 * permission or a change to approve, a question, a finished turn, a failed
 * one, a subscription limit crossing its alert threshold.
 */
export type NotificationKind = 'approvals' | 'questions' | 'direct' | 'optional' | 'updates' | 'finished' | 'errors' | 'limits';
/** Desktop keeps its original categories. A phone can distinguish direct messages and optional questions. */
export const DESKTOP_NOTIFICATION_KINDS: readonly NotificationKind[] = ['approvals', 'questions', 'finished', 'errors', 'limits'];
export const PHONE_DEFAULT_KINDS: readonly NotificationKind[] = ['approvals', 'questions', 'direct', 'updates'];
export const NOTIFICATION_KINDS: readonly NotificationKind[] = [...PHONE_DEFAULT_KINDS, 'optional', 'finished', 'errors', 'limits'];
/** Older peers and desktop settings group these under the original switches. */
export function desktopKind(kind: NotificationKind): NotificationKind {
  return kind === 'direct' ? 'finished' : kind === 'optional' ? 'questions' : kind;
}
/** A Web Push payload, as the core sends it and the service worker reads it. */
export interface PushPayload {
  title: string;
  body: string;
  threadId: string | null;
  tag: string;
  label?: NotificationLabel;
  /** What the notification is about; the test notification has none. */
  kind?: NotificationKind;
  /** The app icon's count after this notification. */
  badge?: number;
  /** What a label's words leave a place for: `{percent}` in a limit alert. */
  values?: { percent: string };
  /**
   * The id of the machine the thread is on. Every push to a device of the
   * group carries it, direct or passed on by another member through the
   * device's push home: the app's own page belongs to no machine and opens the
   * thread there. A key of the older kind gets it only when passed on.
   */
  core?: string;
}
/** The most `messages.list` will ever hand back in one call, whatever `limit` says. */
export const MESSAGE_PAGE_MAX = 200;
/**
 * Serialized UTF-8 bytes of a page's message array, including its brackets and
 * commas, shared by both halves of a page around a saved reading position.
 * One complete message may exceed this budget to advance pagination,
 * provided the full RPC response still fits `RPC_MAX_FRAME_BYTES`. A reconnect
 * tail must fit this budget in full; otherwise `threads.get` returns a page.
 */
export const MESSAGE_PAGE_MAX_BYTES = 12 * 1024 * 1024;
/**
 * The `maxBytes` of a first visit: about what a desktop screen draws, once
 * successful tool outputs stay on the core. Forty messages of one long thread
 * weighed 9.5 MB on 2026-10-13, for one screen of answers and folded runs.
 */
export const INITIAL_PAGE_BYTES = 128 * 1024;
/**
 * What a client strips from a page it asks for, for the features its core
 * announced: tool outputs, file contents, pictures, long tool parts and
 * finished reasoning stay on the core until a card or a step opens. The app's pages and the transfer bench
 * (`bench/transfer/measure.ts`) ask with the same.
 */
export function lightPageFlags(features: CoreInfo['features']): { compactTools: true; compactFiles?: true; compactImages?: true; compactToolParts?: true; compactThinking?: true } {
  return {
    compactTools: true,
    ...(features?.threadSnapshots ? { compactFiles: true as const } : {}),
    ...(features?.readingPages ? { compactImages: true as const } : {}),
    // Long tool inputs and diffs too, and no message too heavy to open.
    ...(features?.deferredToolParts ? { compactToolParts: true as const } : {}),
    // Finished reasoning as its first words: the fold draws only its title.
    ...(features?.deferredThinking ? { compactThinking: true as const } : {}),
  };
}
/** The `maxBytes` of each page a reader scrolls into, above or below the window. */
export const READING_PAGE_BYTES = 256 * 1024;
/** Why a `maxBytes` is refused, or null: a positive whole count of bytes. */
export function pageBytesProblem(maxBytes: unknown): { field: 'maxBytes'; expected: string } | null {
  return maxBytes === undefined || (Number.isSafeInteger(maxBytes) && (maxBytes as number) > 0) ? null
    : { field: 'maxBytes', expected: 'a positive integer count of serialized UTF-8 bytes' };
}
/** The byte budget a page read with `maxBytes` gets: never above `MESSAGE_PAGE_MAX_BYTES`. */
export function pageBytes(maxBytes: number | undefined): number {
  return maxBytes === undefined ? MESSAGE_PAGE_MAX_BYTES : Math.min(maxBytes, MESSAGE_PAGE_MAX_BYTES);
}
/** The longer side, in pixels, of the copy `messages.attachment` sends with `display`. */
export const DISPLAY_IMAGE_MAX = 1280;
/**
 * The longer side of the copy `messages.attachment` sends with `display` and
 * `thumb`: a prompt's thumbnail is 88 px tall and at most 1.8 times as wide,
 * so 320 px stays sharp on a 2x screen with 16 times fewer pixels than 1,280.
 */
export const DISPLAY_THUMB_MAX = 320;

/** Maximum long edges of chat previews, in device pixels. Quantized to bound cached copies. */
export const CHAT_PREVIEW_SIZES = [192, 320, 384, 480, 576, 704, 832, 1024, 1280, 1536, 1792, 2048] as const;
export type ChatPreviewSize = typeof CHAT_PREVIEW_SIZES[number];
export const CHAT_PREVIEW_IMAGES = /^image\/(png|jpeg|gif|webp|avif|bmp)$/;

export function chatPreviewSize(pixels: number): ChatPreviewSize {
  return CHAT_PREVIEW_SIZES.find(size => size >= pixels) ?? CHAT_PREVIEW_SIZES.at(-1)!;
}

export function chatPreviewSizeProblem(value: unknown): { field: 'previewMax'; expected: string } | null {
  return value === undefined || CHAT_PREVIEW_SIZES.some(size => size === value) ? null
    : { field: 'previewMax', expected: CHAT_PREVIEW_SIZES.join(', ') };
}

/**
 * What `artifacts.prove` cites. Without `messageId` the core cites the newest
 * message of the thread, the running turn included, holding a completed
 * command with `line` as one of its output lines (`proofMessage`).
 */
export interface ProofSource { threadId: ThreadId; messageId?: MessageId; line: string; unchecked: string; path?: string }

export class ProofInputError extends Error {
  constructor(readonly field: keyof ProofSource, expected: string) {
    super(`artifacts.prove.${field}: ${expected}`);
  }
}

function recordedCommand(tool: Extract<MessagePart, { type: 'tool' }>): string {
  const input = typeof tool.input === 'object' && tool.input ? tool.input as Record<string, unknown> : {};
  const command = input.command ?? input.cmd;
  if (typeof command === 'string') return command.trim();
  return Array.isArray(command) && command.length > 0 && command.every(arg => typeof arg === 'string') ? JSON.stringify(command) : '';
}

/** The trimmed output line a proof quotes, or the reason it cannot be one. */
function proofLine(line: unknown): string {
  if (typeof line !== 'string' || !line.trim() || line.length > 1000 || /[\r\n]/.test(line)) {
    throw new ProofInputError('line', 'expected one output line of 1 to 1000 characters');
  }
  return line.trim();
}

/** A completed command with the line as one of its output lines: the parts a proof may cite. */
function citedCommands(parts: readonly MessagePart[], line: string): { part: Extract<MessagePart, { type: 'tool' }>; command: string }[] {
  return parts.flatMap(part => {
    if (part.type !== 'tool' || (part.status !== 'done' && part.status !== 'error') || !part.output?.split(/\r?\n/).some(output => output.trim() === line)) return [];
    const command = recordedCommand(part);
    return command ? [{ part, command }] : [];
  });
}

/**
 * The message a proof without a message ID cites: the first of `newestFirst`
 * holding a completed command with the trimmed line as one of its output lines.
 */
export function proofMessage<M extends Pick<Message, 'id' | 'parts'>>(line: string, newestFirst: Iterable<M>): M {
  const wanted = proofLine(line);
  for (const message of newestFirst) if (citedCommands(message.parts, wanted).length) return message;
  throw new ProofInputError('line', `no tool output of this thread has the line ${JSON.stringify(wanted)}; every completed command of its messages was searched, the running turn included`);
}

/**
 * Compose a journal-backed proof in the existing Markdown and attachment
 * renderers. With `latest`, the last matching command of the message wins
 * (a proof found by its line); without it the line must name exactly one.
 */
export function proofPart(source: ProofSource & { messageId: MessageId }, parts: readonly MessagePart[], { latest = false } = {}): Extract<MessagePart, { type: 'text' }> {
  const line = proofLine(source.line);
  if (typeof source.unchecked !== 'string' || !source.unchecked.trim() || source.unchecked.length > 1000) {
    throw new ProofInputError('unchecked', 'expected 1 to 1000 characters describing what remains unchecked');
  }
  if (source.path !== undefined && (typeof source.path !== 'string' || !source.path.trim())) {
    throw new ProofInputError('path', 'expected a capture path inside the checkout');
  }
  const commands = citedCommands(parts, line);
  if (commands.length === 0 || (commands.length > 1 && !latest)) throw new ProofInputError('line', 'expected a line from exactly one completed command in this message');
  const { part, command } = commands.at(-1)!;
  const { toolId, exitCode } = part;
  const status = part.status === 'error' || (exitCode != null && exitCode !== 0) ? 'error' as const : 'done' as const;
  const proofSource = { messageId: source.messageId, toolId, status, ...(exitCode == null ? {} : { exitCode }) };
  const evidence = `${command}\n${line}`;
  let fenceLength = 3;
  for (const run of evidence.matchAll(/`{3,}/g)) fenceLength = Math.max(fenceLength, run[0].length + 1);
  const fence = '`'.repeat(fenceLength);
  return { type: 'text', text: `${fence}\n${evidence}\n${fence}\n\n${source.unchecked.trim()}`, proof: true, proofSource };
}

export interface MessagesRpcMethods {
  /** Explicitly publish a bounded file snapshot from this thread's working directory. */
  'artifacts.publish': { params: { threadId: ThreadId; path: string }; result: Message };
  /**
   * Publish a line of a completed tool's output and optionally a snapshot from
   * the thread's checkout. Without `messageId`, the newest message of the
   * thread with the line as one of its command output lines is cited.
   */
  'artifacts.prove': { params: ProofSource; result: Message };
  /**
   * `view: true` asks for the address a published view opens as a page at
   * (`VIEW_ROUTE`), which only an artifact carrying `view` has; without it the
   * address downloads. `previewMax` asks for the cached chat image at that
   * maximum long edge. Use `ticket: false` for an inline preview on a relay.
   * A source that cannot be rendered has no preview URL.
   */
  'artifacts.read': { params: { threadId: ThreadId; messageId: MessageId; artifactId: string; renew?: string; view?: true; previewMax?: ChatPreviewSize; ticket?: boolean }; result: ArtifactContent };
  /**
   * Publish an HTML page of this thread's working directory as an inline view
   * (`boite view`). Local files it names are embedded, a remote resource or a
   * script error refuses it with the reason, and `checked` says whether a
   * headless browser loaded it on this machine before it was accepted.
   * `advice` is what would make the page look more like the app (a fixed
   * color, a font of its own): it never refuses a publish.
   */
  'artifacts.view': { params: { threadId: ThreadId; path: string; title?: string }; result: { message: Message; checked: boolean; advice: string[] } };
  /** Render a private draft with the view kit; optionally run an async DOM check at each width. Publishes nothing. */
  'artifacts.viewCheck': { params: { threadId: ThreadId; path: string; script?: string; scheme?: 'dark' | 'light' }; result: { checked: boolean; errors: string[]; advice: string[]; captures: ViewCheckCapture[] } };
  /**
   * The address (`VIEW_ROUTE`) where a ```` ```view ```` block of an answer
   * opens as a page: its HTML, at most `VIEW_BLOCK_MAX_BYTES`, wrapped like a
   * published view (policy, theme, kit) and held in memory, never on disk or
   * in the journal. The same HTML keeps its address while the ticket lives.
   */
  'artifacts.viewBlock': { params: { html: string }; result: { url: string } };
  'artifacts.preview': { params: { threadId: ThreadId; path: string }; result: { url: string; shown: boolean } };
  'artifacts.previewClose': { params: { threadId: ThreadId; path: string }; result: { ok: true } };
  /** Push credentials are owned by the authenticated pairing, never a caller-supplied session id. */
  /** `kinds` is what this device's subscription receives, every kind when it never chose. */
  'push.status': { params: Record<string, never>; result: { publicKey: string; subscribed: boolean; kinds?: NotificationKind[]; phoneKinds?: NotificationKind[] } };
  /** Older cores use only `kinds`. A phone supplies its finer filter separately. */
  'push.subscribe': { params: { endpoint: string; keys: { p256dh: string; auth: string }; kinds?: NotificationKind[]; phoneKinds?: NotificationKind[] }; result: { ok: true } };
  /** The kinds this device's subscription receives from now on, without subscribing again. An empty list receives nothing. */
  'push.kinds': { params: { kinds: NotificationKind[]; phoneKinds?: NotificationKind[] }; result: { ok: true } };
  'push.unsubscribe': { params: Record<string, never>; result: { ok: true } };
  'push.test': { params: Record<string, never>; result: { ok: true } };
  /**
   * A new conversation in a worktree of this project is on screen: the core asks the project's remote what its default
   * branch has now, so that a message pasted and sent at once starts from that and waits for nobody.
   */
  'drafts.expect': { params: { projectId: ProjectId }; result: { ok: true } };
  /** Reserve the final workspace and initialize a native session without publishing a conversation or sending text. */
  'drafts.prepare': {
    params: Omit<RpcMethods['threads.create']['params'], 'title' | 'preparationId' | 'subscribe' | 'clientRequestId' | 'first'> & { preparationId: string };
    result: { preparationId: string; threadId: ThreadId };
  };
  /** Release only the named reservation owned by this connection, including preparation still in flight. */
  'drafts.release': { params: { preparationId: string }; result: { ok: true } };
  /** A draft has no threadId yet. Existing threads must allow disk-backed transfers. */
  'attachments.begin': { params: { threadId?: ThreadId; name: string; mimeType: string; bytes: number }; result: { id: string } };
  'attachments.append': { params: { id: string; offset: number; data: string }; result: { offset: number; file?: FileAttachment } };
  'attachments.cancel': { params: { id: string }; result: { ok: true } };
  /** Transfer one validated attachment before Send. The lease belongs to this connection. */
  'attachments.upload': { params: { attachment: Attachment }; result: { id: string } };
  'attachments.release': { params: { ids: string[] }; result: { ok: true } };
  /**
   * One page of older messages, oldest first inside the page: what was written
   * before `before`, at most `limit` (`MESSAGE_PAGE` by default, `MESSAGE_PAGE_MAX`
   * whatever is asked), within `MESSAGE_PAGE_MAX_BYTES`. One complete message
   * can exceed the page byte budget for progress. Without `compactToolParts`, a
   * message or full response exceeding `RPC_MAX_FRAME_BYTES` is refused by
   * name, never truncated; with it, the message is cut to `MESSAGE_SENT_MAX_BYTES`.
   * The result's own `before` is the next cursor, null once
   * the first message of the thread is in hand. An unknown thread is a not-found;
   * a `before` that is not a message of that thread is refused by name.
   *
   * `after` instead of `before` asks for the messages written after it, the
   * page a reader scrolls down into from a page cut by `around`. The result's
   * `after` is then the next cursor, null once the page reaches the last
   * message, and its `before` is null. `from` instead asks for the messages
   * from that position on, 0 being the thread's first, with `before` and
   * `after` the cursors around the page (`features.messagePositions`). Exactly
   * one of the three is given; a `from` that is not a whole number from 0 up is
   * refused by name. `offset` is the position of the page's first message,
   * left out by cores without that feature.
   * `maxBytes` lowers the byte budget as it does for `threads.get`.
   * `fullText` keeps prose whole while leaving heavy tool inputs, documents
   * and images deferred as `compactToolParts` does. `omitThinking` strips
   * thinking text so an unchecked reasoning block cannot push a message past
   * `RPC_MAX_FRAME_BYTES`. `omitTools` drops tool parts (`true`) or running
   * tool calls (`'running'`) before measuring page and frame limits.
   * `compactThinking` sends finished reasoning as `threads.get` does.
   */
  'messages.list': {
    params: { threadId: ThreadId; before?: MessageId; after?: MessageId; from?: number; limit?: number; maxBytes?: number; compactTools?: boolean; compactFiles?: boolean; compactImages?: boolean; compactToolParts?: boolean; compactThinking?: boolean; fullText?: boolean; omitThinking?: boolean; omitTools?: boolean | 'running' };
    result: { messages: Message[]; before: MessageId | null; after?: MessageId | null; turns?: Turn[]; offset?: number };
  };
  /**
   * The messages of one conversation that hold every word of `query`, wherever
   * in the message, without case or accents: what a client that holds only
   * some pages needs to find a phrase in all of it. The client tells where the
   * phrase is drawn. An answer ends at 256 KiB or 4,000 messages read, the
   * newest first across answers and oldest first inside one; `before` is then
   * the cursor for the next one, null once the first message was read.
   * `offsets` is the position of each message in the conversation.
   *
   * Messages carry only the parts a page shows words of: texts, plans and
   * council titles. Any other part comes as an empty reasoning step, so the
   * parts keep their index. A blank query finds nothing
   * (`features.messageFind`).
   */
  'messages.find': {
    params: { threadId: ThreadId; query: string; before?: MessageId };
    result: { messages: Message[]; offsets: number[]; before: MessageId | null };
  };
  /** The full output of a tool already visible in this conversation. No filesystem path is accepted. */
  'messages.toolOutput': {
    params: { threadId: ThreadId; messageId: MessageId; toolId: string };
    result: { output: string | null };
  };
  /**
   * The whole tool call a page deferred (`outputDeferred`, `inputDeferred`,
   * `documentsDeferred`), as journalled. No filesystem path is accepted. A call
   * too heavy for one frame is refused by name; the thread around it still reads.
   * With `diffsOnly`, only diff documents and diff-bearing inputs or outputs are
   * returned so an unrelated heavy output or attachment does not block a diff export.
   */
  'messages.toolPart': {
    params: { threadId: ThreadId; messageId: MessageId; toolId: string; diffsOnly?: boolean };
    result: { part: Extract<MessagePart, { type: 'tool' }> };
  };
  /**
   * The whole text of a reasoning step a page sent as its preview
   * (`textDeferred`), by its index in the message, as journalled. A part that
   * is not reasoning is refused by name.
   */
  'messages.thinking': {
    params: { threadId: ThreadId; messageId: MessageId; partIndex: number };
    result: { text: string };
  };
  /**
   * Read one journalled attachment on demand. No filesystem path or executable
   * is accepted. With `display`, a PNG, JPEG or WebP picture comes as the copy
   * the timeline draws: WebP at quality 80, at most `DISPLAY_IMAGE_MAX` pixels
   * on its longer side, made once and kept by the core, with `mimeType`
   * `image/webp`. A screenshot of 1.5 MB becomes about 100 KB. A plain read
   * still returns the original, which the viewer and a download ask for. A GIF,
   * a picture the core cannot convert or one its copy would not shrink, and any
   * other file, come as they are, without `mimeType`. An older core ignores
   * `display` the same way.
   *
   * `thumb` with `display` asks for the copy a thumbnail draws: at most
   * `DISPLAY_THUMB_MAX` pixels, WebP at quality 75, made once and kept like
   * the larger one. An older core ignores it and sends the larger copy.
   *
   * `ticket` asks for the bytes as a `FILE_ROUTE` path instead of base64:
   * `data` is then empty, `url` is the path (`/file/<ticket>`) to resolve
   * against the origin the client reached the core by, `mimeType` is always
   * set and `bytes` is the size. The route answers it with immutable caching,
   * since the bytes of a message's part never change, or `no-store` for an
   * incognito conversation, which leaves nothing behind. The same ticket
   * comes back for the same part and copy while it lives, so the HTTP cache
   * keeps it, and each load renews it for `FILE_TICKET_TTL_MS`. A copy the
   * core could not keep comes as base64 even with `ticket`. A client that
   * cannot fetch that address (the desktop shell through a relay, whose
   * policy only admits `/file/` at a machine's own address) leaves `ticket`
   * out and gets base64, as an older core answers.
   * Measured on 2026-10-17 with `bun run bench/media-wire.ts --browser`: ten
   * 1920 by 1080 screenshots opened on a thread cost 1,762 KB as base64 large
   * copies and 86 KB as ticketed thumbnails on loopback, and Chromium went from
   * the answers to decoded pictures in 93 ms and 12 ms.
   */
  'messages.attachment': {
    /** `previewMax` requests a chat-sized copy. A small original may answer if it already fits. */
    params: { threadId: ThreadId; messageId: MessageId; partIndex: number; display?: boolean; thumb?: boolean; ticket?: boolean; previewMax?: ChatPreviewSize };
    result: { data: string; mimeType?: string; url?: string; bytes?: number };
  };
}

export interface MessagesRpcEvents {

  /** Subscribed threads only, from here to `permission.resolved`. */
  'message.started': Message;
  /** Text appended to the part at `partIndex`. */
  'message.delta': { threadId: ThreadId; messageId: MessageId; partIndex: number; text: string };
  /** A part created or replaced whole (tool call state, permission card). */
  'message.part': { threadId: ThreadId; messageId: MessageId; partIndex: number; part: MessagePart };
  'message.completed': { threadId: ThreadId; messageId: MessageId; state: Message['state'] };
  /**
   * `messageId` and every message after it left the thread (`threads.rewind`),
   * and so did their turns. A client holding the thread drops them; one that
   * does not hold `messageId` reads the thread again.
   */
  'message.truncated': { threadId: ThreadId; messageId: MessageId };
  /**
   * The messages a kept rewind removed, from `messageId` on, are back at the
   * end of the thread (`threads.unrewind`). A client that does not hold
   * `messageId` reads the thread again.
   */
  'message.restored': { threadId: ThreadId; messageId: MessageId };
}
