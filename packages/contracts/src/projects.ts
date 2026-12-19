import type { ProjectId, Timestamp } from './ids';

// ---------------------------------------------------------------------------
// Projects and threads.
// ---------------------------------------------------------------------------

/** Maximum UTF-16 code units in a renamed display name, keeping journal entries and broadcasts bounded. */
export const PROJECT_NAME_MAX = 1024;

export interface Project {
  id: ProjectId;
  name: string;
  path: string;
  createdAt: Timestamp;
  /** Precheck Worktree in new drafts. An absent value means off; existing drafts keep their choice. */
  worktreeDefault?: boolean;
  /**
   * Once a quiescent worktree conversation's pull requests are all merged or
   * closed, ask its agent whether the thread can go to Done; the agent decides
   * (`agent.done`). Nothing is put away by itself. Missing means enabled. The
   * name is older than this meaning and stays for clients of other versions.
   */
  autoArchiveMergedPr?: boolean;
  /**
   * Remove a worktree the core created once every thread in it is archived or
   * done and its work is settled: the exact head merged in a PR, or nothing
   * missing from every other branch. Absent from a core older than this field;
   * otherwise true unless the owner turned it off.
   */
  autoRemoveWorktrees?: boolean;
  /**
   * The folder holds a `.git`, read on every answer rather than stored: the
   * test `threads.create.worktree` applies. Absent before the core's first
   * check of the folder answers, and from a core older than this field: a
   * client offers worktrees only on `true`.
   */
  repository?: boolean;
  /**
   * `drafts` on the one project `projects.drafts` made in the machine's
   * Documents folder, read from the path on every answer like `repository`.
   * A thread started there without a `cwd` gets a folder of its own inside it.
   * Absent on every other project and from a core older than this field.
   */
  kind?: 'drafts';
  /**
   * Put away with `projects.archive`: out of the sidebar, its threads and their
   * processes left as they were. A new thread in it brings it back. Absent when
   * false and from a core older than this field.
   */
  archived?: boolean;
  /**
   * How many of its own threads are archived, sub-threads left out, counted on
   * every answer; `project.updated` carries the new count when one is archived
   * or restored. Absent when none and from a core older than this field.
   */
  archivedThreads?: number;
  /**
   * How many of `archivedThreads` are done: marked done or archived after
   * their PR merged (`doneAt` set). The rest were archived by hand to be
   * picked up later. Absent when none and from a core older than this field.
   */
  doneThreads?: number;
  /**
   * The latest user activity among `archivedThreads`: the last user message,
   * or creation time without one. The recent order reads it beside the
   * visible threads, so archiving or finishing the newest conversation leaves
   * the project where it was. Absent when none and from a core older than
   * this field.
   */
  archivedActivityAt?: Timestamp;
  /**
   * The project's folder is gone from the disk: deleted, moved or renamed
   * since it was added. Read on every answer like `repository`, and
   * `project.updated` follows when it changes. A thread cannot start there
   * until the folder is back; removing the project still works. Absent while
   * the folder is there, while the disk gave no clear answer (a share whose
   * host sleeps) and from a core older than this field.
   */
  missing?: boolean;
  /**
   * What the sidebar draws in place of the project's initial, detected from
   * its folder after it was added and on `projects.refreshIcon`, never while a
   * list is answered. An `image` carries only its version: the bytes come
   * from `projects.icon`, once per version, so a list stays a few bytes per
   * project. Absent when nothing was found, before the first detection and
   * from a core older than this field.
   */
  icon?: ProjectIcon;
  /**
   * The id of the category the owner or an agent put the project in
   * (`projects.setCategory`), one of `projects.categories`. Absent when it has
   * none and from a core older than this field. Only the custom order of the
   * sidebar draws it, while the `project-categories` experiment is on.
   */
  category?: string;
}

/** Maximum UTF-16 code units in a category's name after trimming. */
export const PROJECT_CATEGORY_NAME_MAX = 64;

/**
 * A group of projects the owner names and orders in the sidebar's custom
 * order. A project sits in one category or none; categories hold no other
 * category. Names are unique on a machine, compared without case, so two
 * machines in one list merge the categories that share a name.
 */
export interface ProjectCategory {
  id: string;
  name: string;
}

/**
 * The stacks a project can be recognised by when its folder holds no logo,
 * each drawn by the UI as a small mark. A core only ever names one of these.
 */
export const TECH_ICON_IDS = [
  'unity', 'unreal', 'godot', 'flutter', 'dart', 'electron', 'next', 'nuxt', 'svelte', 'angular',
  'react', 'android', 'swift', 'rust', 'go', 'python', 'dotnet', 'java', 'cpp', 'node',
] as const;
export type TechIconId = (typeof TECH_ICON_IDS)[number];

export type ProjectIcon =
  /** A logo, favicon or app icon read from the folder; `version` changes with its bytes. */
  | { kind: 'image'; version: string }
  /** No image, but the folder reads as this stack. */
  | { kind: 'tech'; id: TechIconId };

/**
 * The `data` of the Refused error `projects.browse` and `projects.add` answer for a path they cannot take: `missing`
 * when nothing is there, `not-a-folder` for a file, `unreadable` when the folder exists but cannot be read
 * (permissions, say), `relative` for a path that does not start at the root, and `device-kept` for a folder a paired
 * device may not add (Boite's data, the home folder or a parent of it, a folder that holds logins).
 */
export interface ProjectBrowseRefusedData {
  field: 'path';
  path: string;
  reason: 'missing' | 'not-a-folder' | 'unreadable' | 'relative' | 'device-kept';
  expected: string;
}

export interface ProjectsRpcMethods {
  /** Owner-only merged-PR visibility policy; absent defaults to enabled. Disabling reveals automatically hidden roots, retaining manual archives. */
  'projects.setAutoArchiveMergedPr': { params: { projectId: ProjectId; enabled: boolean }; result: Project };
  /** Owner-only automatic worktree removal policy; absent defaults to enabled. Turning it off stops future removals only. */
  'projects.setAutoRemoveWorktrees': { params: { projectId: ProjectId; enabled: boolean }; result: Project };

  'projects.list': { params: Record<string, never>; result: Project[] };
  /** A fresh Git and folder-presence check for the project selected in the draft composer. */
  'projects.git': { params: { projectId: ProjectId }; result: Pick<Project, 'repository' | 'missing'> };
  /**
   * Registers an existing folder of the machine running this core as a
   * project. `path` is absolute on that machine, checked there, and must be a
   * directory; `name` (1 to PROJECT_NAME_MAX after trimming) defaults to the
   * folder's name. A folder already registered answers that project. Paired
   * devices may add too (`CoreInfo.features.deviceProjects`). A path it cannot
   * take is refused with `ProjectBrowseRefusedData`.
   */
  'projects.add': { params: { path: string; name?: string }; result: Project };
  /** Change a project's display name without moving its folder. Trimmed names hold 1 to PROJECT_NAME_MAX code units. Paired devices may rename too. Refused for the system drafts project. */
  'projects.rename': { params: { projectId: ProjectId; name: string }; result: Project };
  /**
   * Folder navigation on the machine running this core, for the Add a project form: folder names only, never a file.
   * Paired devices may browse too. A path it cannot list is refused with `ProjectBrowseRefusedData`.
   */
  'projects.browse': {
    params: { path?: string };
    result: { path: string; parent: string | null; directories: { name: string; path: string }[] };
  };
  /**
   * Hide a project and stop its running threads. Saved threads are archived and
   * their messages, turns, usage and traces stay on disk. Incognito threads and
   * their transcripts are erased. Adding the same folder restores the project
   * and reopens the saved threads that were open.
   */
  'projects.remove': { params: { projectId: ProjectId }; result: { ok: true } };
  /**
   * Put a project away, or bring it back with `archived: false`. Nothing else
   * changes: its threads keep their state and a running one keeps running.
   * Refused on the drafts project, which a thread with no folder lands in.
   */
  'projects.archive': { params: { projectId: ProjectId; archived?: boolean }; result: Project };
  /** Owner only. Persist a project's default for new drafts and broadcast project.updated. Enabling requires a Git repository. */
  'projects.setWorktreeDefault': { params: { projectId: ProjectId; enabled: boolean }; result: Project };
  /**
   * The image of a project whose `icon.kind` is `image`, as a `data:` URL for
   * an `<img>` (an SVG drawn that way runs no script and loads nothing), at
   * most 256 KB before encoding. Read from the journal, not the folder. Refused
   * with `field: 'projectId'` for a project whose icon is not an image.
   */
  'projects.icon': { params: { projectId: ProjectId }; result: { version: string; dataUrl: string } };
  /**
   * Detects the project's icon again from its folder, stores it and answers
   * the project; `project.updated` follows when the icon changed. Owner only:
   * it reads the disk.
   */
  'projects.refreshIcon': { params: { projectId: ProjectId }; result: Project };
  /**
   * The drafts project: `Boite` in the Documents folder of the machine running
   * this core, or `BOITE_DRAFTS_DIR` when set. The folder and the project are
   * made on the first call and returned as they are on every later one, so a
   * client can ask for it right before its first send.
   */
  'projects.drafts': { params: Record<string, never>; result: Project };
  /**
   * The files of a project a mention can name, ranked on the query: relative
   * paths with `/` separators, `.git`, `node_modules` and what the root
   * `.gitignore` names by plain name left out. `total` is the number of
   * matches, `files` the first `limit` of them (50 unless asked otherwise, 200
   * at most), and `capped` says the walk stopped at the file cap, so a match
   * may be missing.
   */
  'projects.files': {
    params: { projectId: ProjectId; query: string; limit?: number };
    result: { files: string[]; total: number; capped: boolean };
  };
  /** The project categories of this machine, in the owner's order. Empty on a machine that never made one. */
  'projects.categories': { params: Record<string, never>; result: ProjectCategory[] };
  /**
   * Makes a category at the end of the order. `name` holds 1 to
   * PROJECT_CATEGORY_NAME_MAX code units after trimming. A name already used,
   * whatever its case, answers that category and changes nothing. Refused in a
   * build without the `project-categories` experiment, as the other writes.
   */
  'projects.addCategory': { params: { name: string }; result: ProjectCategory };
  /** Renames a category. Refused with `field: 'name'` when another category has that name. */
  'projects.renameCategory': { params: { categoryId: string; name: string }; result: ProjectCategory };
  /** Deletes a category. Its projects stay, with no category; a `project.updated` follows for each. */
  'projects.removeCategory': { params: { categoryId: string }; result: { ok: true } };
  /** Puts the categories in this order. `categoryIds` names every category once. */
  'projects.orderCategories': { params: { categoryIds: string[] }; result: ProjectCategory[] };
  /** Puts a project in a category, or out of any with `categoryId: null`. Archived projects keep theirs. */
  'projects.setCategory': { params: { projectId: ProjectId; categoryId: string | null }; result: Project };
}

export interface ProjectsRpcEvents {
  /**
   * A project `projects.add` created, or a removed one it brought back, then a
   * `thread.created` for each of its threads. A listed path returns its project
   * without one.
   */
  'project.added': Project;
  /** A project `projects.remove` took out of the lists, after the `thread.removed` of each of its threads. */
  'project.removed': { projectId: ProjectId };
  /** A project renamed, archived or restored, one whose count of archived threads moved, or one whose icon changed. */
  'project.updated': Project;
  /** The categories after one was made, renamed, deleted or moved: the whole list, in order. */
  'project.categories': { categories: ProjectCategory[] };
}
