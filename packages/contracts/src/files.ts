import type { GitChange, GitDiff } from './git';
import type { ThreadId, Timestamp } from './ids';

export interface FileEntry {
  name: string;
  /** Relative to the thread's working directory, forward slashes. */
  path: string;
  kind: 'file' | 'dir';
  bytes: number | null;
  modifiedAt: Timestamp;
}

/**
 * What `files.read` answers. Text comes inline; a picture, a video, a sound or
 * anything else binary comes as a `url` that is a path on the core's HTTP
 * server (`/file/<ticket>`), for the client to resolve against the origin it
 * reached the core by. It is valid for `FILE_TICKET_TTL_MS` and answers range
 * requests so a video seeks. A PDF up to `FILE_PDF_PREVIEW_BYTES` whose
 * bytes start as one also carries them, base64, in `data`: the ticket only
 * downloads, so the panel draws its preview from those bytes. A text that is
 * not all UTF-8 is `lossy`: what could not be read was replaced, and saving
 * that text over the file would lose it. A text that is not the whole file as
 * it is, lossy or truncated, comes with a `url` too, for its download.
 */
export type FileContent =
  | { kind: 'text'; path: string; bytes: number; modifiedAt: Timestamp; text: string; truncated: boolean; language: string | null; lossy?: true; url?: string }
  | { kind: 'image' | 'video' | 'audio' | 'binary'; path: string; bytes: number; modifiedAt: Timestamp; mime: string; url: string; data?: string };

/** Path prefix of the ticketed file route: `GET <core>/file/<ticket>`. */
export const FILE_ROUTE = '/file';
export const FILE_TICKET_TTL_MS = 10 * 60 * 1000;
/** A text file is read whole up to this size, then cut and marked truncated. */
export const FILE_MAX_BYTES = 2 * 1024 * 1024;
/** The largest PDF `files.read` sends with its bytes for a preview: its base64 stays well inside `RPC_MAX_FRAME_BYTES`. */
export const FILE_PDF_PREVIEW_BYTES = 8 * 1024 * 1024;
export const DIFF_MAX_BYTES = 1024 * 1024;
export const FILES_LIST_MAX = 2000;

/** `files.changeDiff`: a `GitDiff` whose sides may be the calls' own edits rather than the whole file. */
export interface AgentDiff extends GitDiff {
  partial: boolean;
}

export interface FilesRpcMethods {

  /** One directory of the working directory, `path` relative to it or empty for the root. Directories first. */
  'files.list': { params: { threadId: ThreadId; path?: string }; result: FileEntry[] };
  'files.read': { params: { threadId: ThreadId; path: string }; result: FileContent };
  /**
   * The files a chat link names in the working directory. A path there as
   * written answers itself. Otherwise an agent named a file by the tail of its
   * path (`core.md` for `.local/core.md`): the answer is the shallowest files
   * whose relative path ends with it, `/` separators, `.git`, `.boite` and
   * `node_modules` left out. Empty when none does. Owner only.
   */
  'files.locate': { params: { threadId: ThreadId; path: string }; result: string[] };
  /**
   * For a working directory outside a Git repository, the files this thread's
   * agent created, changed or deleted there, read from its own finished calls
   * (diff documents, patch lists, write and edit inputs), sorted by path. A file
   * whose content is back where it started is left out; a path outside the
   * directory is never listed. `additions` and `deletions` are null when the
   * file is binary or the calls do not tell what it held before.
   */
  'files.changes': { params: { threadId: ThreadId }; result: { changes: GitChange[] } };
  /**
   * One file of `files.changes`, its two sides: the file on disk now, and what
   * it held before the thread's first change to it, rebuilt by undoing the
   * calls' edits. When a later change outside those calls stops them from
   * undoing, `partial` is true and the sides are the calls' own edits, before
   * and after, one under the other. A path no call changed is refused by name.
   */
  'files.changeDiff': { params: { threadId: ThreadId; path: string }; result: AgentDiff };
  /** The editor's save. Owner only: the agent has its own hands on the disk. */
  'files.write': { params: { threadId: ThreadId; path: string; text: string; onlyNew?: boolean }; result: { bytes: number; modifiedAt: Timestamp } };
}
