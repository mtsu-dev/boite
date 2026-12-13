import { createHash } from 'node:crypto';
import type { CoordinationPeer, DelegatedBuild, RpcParams, ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { PeerRefusal } from '../coordination-wire.ts';
import { invalidParams, refused, requiredText, unavailable } from '../errors.ts';
import { git } from '../git/read.ts';
import { GROUP_THREADS_OFF, memberNamed, peerRefusal } from '../threads/group-spawn.ts';
import { matchingProject } from './projects.ts';

type Request = RpcParams<'delegation.build'>;
type Receipt = { revision: string; code: number | 'waiting' | null };
type Binding = { member: string; project: string; revision: string };
const hash = (...values: string[]) => createHash('sha256').update(JSON.stringify(values)).digest('hex');
const SHA = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;

function commit(value: unknown): string {
  if (typeof value !== 'string' || !SHA.test(value)) throw invalidParams('revision: expected a full lowercase Git commit SHA');
  return value;
}

const REFUSALS = new Map([
  [70, 'BoiteOS did not put the agent in a thread sandbox'],
  [71, 'the project root or its HEAD does not match the requested commit'],
  [72, 'need at least 16 GiB of writable scratch space on the member'],
  [73, 'another linked build holds the host'],
  [74, 'could not extract the commit, symlinks and submodules are unsupported'],
  [75, 'could not limit the job to its allowed CPUs'],
  [76, 'need Cargo.toml and Cargo.lock at the root or in exactly one immediate subdirectory'],
]);

/** Never display a peer-supplied log, command or free-form reason. */
function result(answer: unknown, revision: string): DelegatedBuild {
  const receipt = answer as Partial<Receipt> | null;
  if (receipt?.revision !== revision) throw unavailable('build receipt does not match the requested commit');
  const code = receipt.code;
  if (code === 'waiting') return { revision, state: 'waiting', exitCode: null, reason: 'waiting for BoiteOS admission or completion' };
  if (code === null) return { revision, state: 'unknown', exitCode: null, reason: 'lost the job outcome, check BoiteOS before requesting new work' };
  if (typeof code !== 'number' || !Number.isInteger(code) || code < 0 || code > 255) throw unavailable('invalid build exit code');
  const refusal = REFUSALS.get(code);
  if (refusal) return { revision, state: 'refused', exitCode: code, reason: refusal };
  if (code === 0) return { revision, state: 'succeeded', exitCode: code, reason: 'Cargo build finished' };
  return { revision, state: 'failed', exitCode: code, reason: code === 124 ? 'build timed out' : 'BoiteOS admission or build failed, see the job on the member' };
}

/** The receiver records the request before spawning. After an interrupted
 * run it reports an unknown outcome and keeps the request ID consumed. */
export class LinkedBuilds {
  #active: string | null = null;
  readonly #submitting = new Map<string, Promise<DelegatedBuild>>();
  constructor(private readonly core: Core, private readonly available: (parent: ThreadSummary) => void) {}

  #parent(threadId: string) {
    const parent = this.core.threads.require(threadId);
    this.core.sharedAccess.denyTool(threadId);
    if (parent.parentThreadId || this.core.delegation.remote.parentOf(threadId) || parent.agentSessionId || parent.incognito) {
      throw refused('build needs an ordinary top-level conversation');
    }
    if (parent.permissionMode === 'plan') throw refused('build is unavailable in plan mode');
    this.available(parent);
    const config = this.core.coordination.config(threadId);
    if (config.mode === 'off' || config.paused || !config.remote) throw refused('build needs communication with other machines enabled for this conversation');
    const project = this.core.projects.require(parent.projectId);
    if (this.core.projects.isDrafts(project)) throw refused('build needs a project, not a draft');
    return { parent, project };
  }

  async request(params: Request): Promise<DelegatedBuild> {
    if (Object.keys(params).some(k => !['threadId', 'machine', 'requestId', 'revision'].includes(k))) {
      throw invalidParams('build: expected threadId, machine, requestId and optional revision only');
    }
    const { parent, project } = this.#parent(params.threadId);
    const name = requiredText(params.machine, 'machine', 128);
    const peer = memberNamed(this.core, name, 'delegation.build');
    const id = hash(parent.id, requiredText(params.requestId, 'requestId', 128));
    const key = 'linked-build-sent:' + id;
    const revision = params.revision === undefined ? undefined : commit(params.revision);
    const lookup = () => this.core.journal.getSetting(key) as Binding | undefined;
    let known = lookup();
    if (!known) {
      if (!revision) throw refused('requestId: no such build in this conversation');
      const head = await git(this.core, parent.id, parent.cwd, ['rev-parse', '--verify', 'HEAD^{commit}'], undefined, 'a linked build', undefined,
        { GIT_NO_LAZY_FETCH: '1', GIT_NO_REPLACE_OBJECTS: '1', GIT_TERMINAL_PROMPT: '0' });
      if (head.code !== 0 || head.stdout.trim() !== revision) throw refused('revision must match the current conversation HEAD, uncommitted changes are never sent');
      const current = this.#parent(parent.id);
      if (current.parent.cwd !== parent.cwd || current.project.id !== project.id || current.project.name !== project.name
        || memberNamed(this.core, name, 'delegation.build').coreId !== peer.coreId) throw refused('build target changed during validation');
      known = lookup(); // Another request may have won while Git ran.
    }
    const binding = known ?? { member: peer.coreId, project: project.name, revision: revision! };
    if (binding.member !== peer.coreId || binding.project !== project.name || (revision && revision !== binding.revision)) {
      throw refused('requestId already bound to another build');
    }
    // A concurrent read could arrive before the first packet. Share the
    // pending answer. Once settled, even a lost reply only permits a read.
    if (known) return this.#submitting.get(id) ?? this.#send(peer, id, binding, false);
    this.core.journal.setSetting(key, binding);
    const sending = this.#send(peer, id, binding, true);
    this.#submitting.set(id, sending);
    try { return await sending; }
    finally { this.#submitting.delete(id); }
  }

  async #send(peer: CoordinationPeer, id: string, binding: Binding, start: boolean): Promise<DelegatedBuild> {
    let answer: unknown;
    try {
      answer = await this.core.coordination.request(peer, 'delegation.build', {
        id, project: binding.project, revision: binding.revision, start,
      });
    } catch (error) {
      if (error instanceof PeerRefusal) throw peerRefusal(this.core, peer, error, 'run a linked build', { lets: 'request builds there', why: 'what the build is for' });
      throw unavailable('No build reply. Use delegate build status with the same machine and request id. The job may already be running.');
    }
    return result(answer, binding.revision);
  }

  receive(peer: CoordinationPeer, payload: unknown): Receipt {
    const { core } = this;
    if (!core.group.peers().some(p => p.coreId === peer.coreId)) throw refused('build requires a current group member');
    if (core.settings.get().groupThreads !== true) throw refused(GROUP_THREADS_OFF);
    const raw = (payload ?? {}) as Record<string, unknown>;
    if (typeof raw.id !== 'string' || !/^[0-9a-f]{64}$/.test(raw.id) || typeof raw.start !== 'boolean'
      || Object.keys(raw).some(k => !['id', 'project', 'revision', 'start'].includes(k))) throw invalidParams('build: expected id, project, revision and start only');
    const revision = commit(raw.revision);
    const project = requiredText(raw.project, 'project', 200).trim().toLowerCase();
    const key = 'linked-build-received:' + hash(peer.coreId, raw.id);
    const known = core.journal.getSetting(key) as (Receipt & { project: string }) | undefined;
    if (known) {
      if (known.revision !== revision || known.project !== project) throw refused('requestId already bound to another build');
      return { revision, code: known.code === 'waiting' && this.#active !== key ? null : known.code };
    }
    if (!raw.start) throw refused('no receipt on this member, status cannot start a build');
    const target = core.projects.require(matchingProject(core, project, 'build').id);
    const save = (code: Receipt['code']) => {
      core.journal.setSetting(key, { project, revision, code });
      return { revision, code };
    };
    if (this.#active) return save(73);
    const launch = core.procs.platform.linkedBuild?.(revision);
    if (!launch) throw refused('build needs a BoiteOS host with the agents launcher');
    const waiting = save('waiting');
    this.#active = key;
    const finish = (code: number | null) => {
      this.#active = null;
      if (!core.journal.isClosed()) save(code);
    };
    try {
      const child = core.procs.spawn('system:' + key, launch.command, launch.args, {
        cwd: target.path, agentRoot: false, envIsComplete: true, env: launch.env,
      });
      // Drain without retaining or forwarding output. Only os job run --wait's
      // exit status is part of the receipt.
      const drain = (stream: ReadableStream<Uint8Array>) => stream.pipeTo(new WritableStream()).catch(() => {});
      void drain(child.proc.stdout);
      void drain(child.proc.stderr);
      void child.exited.then(code => finish(child.proc.signalCode ? null : code), () => finish(null))
        .catch(() => core.log('warn', 'Could not save a linked build receipt'));
    } catch {
      finish(null);
      return { revision, code: null };
    }
    return waiting;
  }
}
