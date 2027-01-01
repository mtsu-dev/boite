import type { ProjectId, ThreadId } from './ids';

/** Only the owner can approve a source. The frame gets values, never descriptors. */
export type PanelSourceSpec =
  | { kind: 'file'; path: string }
  | { kind: 'https'; url: string }
  | { kind: 'thread' };

export interface PanelSource {
  id: string;
  spec: PanelSourceSpec;
  approved: boolean;
  value?: unknown;
  error?: string;
}

export interface PanelAppSummary {
  id: string;
  /** Absent for that of a mochi or of its subagent, whose conversation is in no project. */
  projectId?: ProjectId;
  threadId: ThreadId;
  name: string;
  mission: string;
  pinned: boolean;
  version: number;
  stateVersion: number;
}

export interface PanelApp extends PanelAppSummary {
  html: string;
  state: unknown;
  sources: PanelSource[];
}

type Scope = { threadId: ThreadId };
type Target = Scope & { id: string };
export interface PanelAppsRpcMethods {
  'panelApps.list': { params: Scope; result: PanelAppSummary[] };
  /** A client holding this exact revision gets an empty html field to reuse its copy. */
  'panelApps.read': { params: Target & { knownVersion?: number }; result: PanelApp };
  'panelApps.create': { params: Scope & { name: string; mission: string; html: string; state?: unknown }; result: PanelApp };
  'panelApps.open': { params: Target; result: PanelAppSummary };
  'panelApps.update': { params: Target & { version: number; html?: string; name?: string; mission?: string }; result: PanelApp };
  'panelApps.restore': { params: Target & { version: number; restore: number }; result: PanelApp };
  'panelApps.save': { params: Target & { stateVersion: number; version: number; state: unknown }; result: PanelApp };
  'panelApps.pin': { params: Target & { pinned: boolean }; result: PanelAppSummary };
  'panelApps.request': { params: Target & { spec: PanelSourceSpec }; result: PanelApp };
  'panelApps.allow': { params: Target & { sourceId: string }; result: PanelApp };
  'panelApps.revoke': { params: Target & { sourceId: string }; result: PanelApp };
  'panelApps.remove': { params: Target & { version: number }; result: { removed: true } };
}

export interface PanelAppsRpcEvents {
  'panelApps.changed': { projectId?: ProjectId; threadId: ThreadId; id: string; change: 'open' | 'update' | 'data' | 'remove' };
}
