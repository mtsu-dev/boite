import type { ThreadId } from './ids';
import type { PairingRole } from './pairing';
import type { ThreadSummary } from './threads';

// ---------------------------------------------------------------------------
// Wire frames: JSON-RPC 2.0 over one WebSocket, one JSON object per frame.
// ---------------------------------------------------------------------------

/**
 * The first character of a chunk frame. A text frame that starts with it is
 * not JSON: it is one slice of an answer to a request that asked for
 * `progress`, as `\u001e{"id":7,"bytes":65536,"total":3400000}\n<slice>`. The
 * slices of one answer go out in order, and other frames may come between them;
 * joined, they are the response frame the core would have sent whole. `bytes` is the
 * UTF-8 size of this slice and `total` that of the whole frame, so a client
 * shows how much of the answer it holds without decoding anything twice.
 * A core without `features.chunkedAnswers` ignores `progress` and answers in one frame.
 *
 * With `features.chunkedRequests` a client cuts a long request the same way, as
 * `\u001e{"id":7,"more":true}\n<piece>`, two requests at a time at most. The core
 * says the line back, without a piece, once it has it. One that is given up ends
 * early, with a space, and the core answers that it is no request, to no id. A
 * client whose hello accepts `answer.paced` says the line of each slice back that
 * has `"paced":true`: whoever sends knows from it how many the road holds, and
 * leaves the rest for later.
 */
export const RPC_CHUNK_MARK = '\u001e';
/** Answers above this many UTF-8 bytes go out as chunk frames of about this size, to a request that asked for `progress`. */
export const RPC_CHUNK_BYTES = 64 * 1024;

/**
 * The code of a sentence the core wrote for a person, and what the sentence
 * names. It rides beside the sentence, in the `data` of a refusal or in a field
 * of its own: a client with words for the code says them in the person's
 * language, any other shows the sentence.
 */
export interface Said {
  says: string;
  [name: string]: unknown;
}

export interface RpcError {
  code: number;
  message: string;
  data?: unknown;
}

export const RpcErrorCode = {
  ParseError: -32700,
  InvalidRequest: -32600,
  MethodNotFound: -32601,
  InvalidParams: -32602,
  Internal: -32603,
  /** `hello` missing, late, or with a wrong token. The socket closes after this. */
  Unauthorized: -32001,
  NotFound: -32004,
  /** A refused descriptor, a refused path, a refused origin. Never silent. */
  Refused: -32010,
  /** The provider or account cannot run right now (unauthenticated, missing binary). */
  Unavailable: -32011,
} as const;

/**
 * The `data` of the Refused error `turns.start` answers while the thread
 * already has a turn queued or running, often one the core opened by itself
 * (held answers to asynchronous questions, an agent resuming on its own). The
 * prompt is not wrong, only early: `thread` is the row as the core has it, and
 * a client keeps the prompt until that turn is over.
 */
export interface TurnInFlightData {
  threadId: ThreadId;
  reason: 'turn-in-flight';
  thread: ThreadSummary;
}

/**
 * The `data` of the Refused error a send or a turn meets when the thread's
 * folder is gone and could not be restored. The thread's row now carries
 * `folderGone`; `threads.recoverFolder` is the way out. Retrying the same
 * send fails the same way.
 */
export interface ThreadCwdGoneData {
  threadId: ThreadId;
  cwd: string;
  reason: 'cwd-gone';
  field: 'cwd';
  expected: string;
}

/** WebSocket close codes the core uses. */
export const RpcCloseCode = {
  Unauthorized: 4001,
  BadOrigin: 4003,
  ProtocolMismatch: 4010,
  /** The device key was removed from the group and must be replaced before pairing. */
  DeviceRevoked: 4011,
} as const;

/** Path of the RPC WebSocket on the core's HTTP server. */
export const RPC_PATH = '/rpc';

/** Query parameter that carries a token when a UI is opened on one by hand. */
export const PAIR_QUERY_PARAM = 'token';
/** Query parameter that carries the one-time grant of a pairing link. */
export const GRANT_QUERY_PARAM = 'grant';
/** How long a pairing grant can wait to be opened. */
export const GRANT_TTL_MS = 10 * 60 * 1000;
/** Every role `pairing.grant` takes; anything else is refused by name. */
export const PAIRING_ROLES: readonly PairingRole[] = ['device', 'owner'];
/**
 * What a client says it is in its `hello`. `plugin` is a desktop-app plugin
 * (`provides.desktopApp`) talking to the core that started it: it signs in
 * with the owner token but is neither Boite's desktop app nor its web app, so
 * its prompts carry no origin note and it cannot host the agent browser.
 */
export const CLIENT_NAMES = ['shell', 'pwa', 'cli', 'plugin', 'test', 'bench'] as const;
export type ClientName = (typeof CLIENT_NAMES)[number];

/** Who can read what a client sends on its way to the core: nobody, only those on its own private network, or anyone. A key travels on the first two. */
export type ClientLink = 'encrypted' | 'private' | 'plain';

/** What a hello's `accepts` may name. Anything else is ignored. */
export const HELLO_ACCEPTED = ['thread.load', 'thread.progress', 'composer.revision', 'answer.paced'] as const;
export type HelloAccepted = (typeof HELLO_ACCEPTED)[number];
