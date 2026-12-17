/*
 * Derived from Dexter by Steelman Labs (https://github.com/Steelman-Labs/dexter,
 * commit 959f53a5), licensed under the Apache License, Version 2.0
 * (http://www.apache.org/licenses/LICENSE-2.0); see THIRD_PARTY_NOTICES.md.
 * Modified for Boite.
 * Ported to TypeScript for Boite from Dexter's `vla_protocol` (messages.py,
 * config.py, protocol version 106): the messages a thin client exchanges with
 * `dexter-server serve`, each a MessagePack map with a `type`. Changes: only
 * the client's subset, TypeScript types instead of dataclasses, and errors
 * that name the field.
 */
import { pack, unpack, type Packed } from './msgpack.ts';

export const PROTOCOL_VERSION = 106;
export const STATE_WIDTH = 5;
export const ROW_WIDTH = 5;
const SESSION_ID = /^[A-Za-z0-9_-]{1,64}$/;

/** WebSocket close codes of the server. */
export const CLOSE_REFUSED = 4400;
export const CLOSE_KEY_REFUSED = 4401;
export const CLOSE_SESSION_OVER = 4410;
export const CLOSE_POLICY = 1008;

export interface Rect { x: number; y: number; w: number; h: number }
export type Row = [number, number, number, number, number];
export type StepStatus = 'none' | 'complete' | 'impossible';

export interface ServerConfig {
  protocolVersion: number;
  controlHz: number;
  imageSchedule: { requestStride: number; imagesPerRequest: number; imageStride: number; imageOnEveryCapture: boolean };
  play: { buttonThreshold: number; cursorDeadzone: number; scrollThreshold: number; scrollGain: number };
  combine: { name: 'play_to_end' | 'replace' | 'play_steps'; numbers: Record<string, number> };
  allowedFeatures: string[];
  model: string | null;
}

export interface Actions {
  sessionId: string;
  rows: Row[];
  firstFrameId: number;
  readFrameId: number;
  inferenceMs: number;
  stepStatus: StepStatus | null;
}

/** What the server sends. Session replies and signals carry no more than their type and id. */
export type ServerMessage =
  | { type: 'server_config'; config: ServerConfig }
  | { type: 'view_set'; capture: Rect }
  | { type: 'view_refused'; reason: string }
  | { type: 'warmup_done' }
  | { type: 'keepalive' }
  | { type: 'session_ready' | 'session_ended'; sessionId: string }
  | { type: 'obs_ack'; sessionId: string; frameId: number }
  | { type: 'actions'; actions: Actions };

export type ClientMessage =
  | { type: 'config'; packageVersion: string }
  | { type: 'view'; display: Rect; wanted: Rect }
  | { type: 'warmup'; jpeg: Uint8Array }
  | { type: 'session_begin' | 'session_end'; sessionId: string }
  | { type: 'instruction'; sessionId: string; text: string; frameId: number }
  | { type: 'obs'; sessionId: string; jpeg: Uint8Array | null; state: number[]; frameId: number; t: number; request: boolean }
  | { type: 'keepalive' };

const rectMap = (rect: Rect) => ({ x: rect.x, y: rect.y, w: rect.w, h: rect.h });

function sessionId(id: string): string {
  if (!SESSION_ID.test(id)) throw new Error(`bad session id ${JSON.stringify(id)}`);
  return id;
}

export function encode(message: ClientMessage): Uint8Array {
  const body = ((): Record<string, Packed> => {
    switch (message.type) {
      case 'config': return { protocol_version: PROTOCOL_VERSION, package_version: message.packageVersion, platform: 'linux', features: [] };
      case 'view': return { display: rectMap(message.display), wanted: rectMap(message.wanted) };
      case 'warmup': return { frame: message.jpeg };
      case 'session_begin':
      case 'session_end': return { session_id: sessionId(message.sessionId) };
      case 'instruction': return { session_id: sessionId(message.sessionId), text: message.text, frame_id: message.frameId };
      case 'obs': return { session_id: sessionId(message.sessionId), frame: message.jpeg, state: message.state, frame_id: message.frameId, t: message.t, request: message.request };
      case 'keepalive': return {};
    }
  })();
  return pack({ type: message.type, ...body });
}

type Raw = { [key: string]: Packed };

function field(raw: unknown, name: string): Packed {
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw) || raw instanceof Uint8Array || !(name in raw)) throw new Error(`missing field '${name}'`);
  return (raw as Raw)[name]!;
}

function str(raw: unknown, name: string): string {
  const value = field(raw, name);
  if (typeof value !== 'string') throw new Error(`field '${name}' must be a string, got ${JSON.stringify(value)}`);
  return value;
}

function bool(raw: unknown, name: string): boolean {
  const value = field(raw, name);
  if (typeof value !== 'boolean') throw new Error(`field '${name}' must be a boolean, got ${JSON.stringify(value)}`);
  return value;
}

function num(raw: unknown, name: string): number {
  const value = field(raw, name);
  if (typeof value !== 'number' || !Number.isFinite(value)) throw new Error(`field '${name}' must be a finite number, got ${JSON.stringify(value)}`);
  return value;
}

function int(raw: unknown, name: string, min = -Infinity): number {
  const value = num(raw, name);
  if (!Number.isInteger(value)) throw new Error(`field '${name}' must be an integer, got ${value}`);
  if (value < min) throw new Error(`field '${name}' must be at least ${min}, got ${value}`);
  return value;
}

function rect(raw: unknown, name: string): Rect {
  const value = field(raw, name);
  const out = { x: int(value, 'x'), y: int(value, 'y'), w: int(value, 'w'), h: int(value, 'h') };
  if (out.w < 1 || out.h < 1) throw new Error(`'${name}' needs a positive size, got ${out.w}x${out.h}`);
  return out;
}

function version(raw: unknown): number {
  const value = field(raw, 'protocol_version');
  if (value !== PROTOCOL_VERSION) throw new Error(`protocol version ${JSON.stringify(value)} is not ${PROTOCOL_VERSION}, the one this client speaks`);
  return value;
}

function features(raw: unknown, name: string): string[] {
  const value = field(raw, name);
  if (!Array.isArray(value) || value.some(item => typeof item !== 'string')) throw new Error(`field '${name}' must be a list of names`);
  return value as string[];
}

function row(value: Packed, index: number): Row {
  if (!Array.isArray(value) || value.length !== ROW_WIDTH) throw new Error(`row ${index} must have ${ROW_WIDTH} values`);
  return value.map((item, at) => {
    if (typeof item !== 'number' || !Number.isFinite(item)) throw new Error(`rows[${index}][${at}] must be a finite number`);
    return item;
  }) as Row;
}

function serverConfig(raw: Raw): ServerConfig {
  const schedule = field(raw, 'image_schedule');
  const play = field(raw, 'play');
  const combine = field(raw, 'combine');
  const name = str(combine, 'name');
  if (name !== 'play_to_end' && name !== 'replace' && name !== 'play_steps') throw new Error(`unknown combine rule ${JSON.stringify(name)}`);
  const numbers = field(combine, 'numbers');
  if (typeof numbers !== 'object' || numbers === null || Array.isArray(numbers) || numbers instanceof Uint8Array) throw new Error("field 'numbers' must be a map");
  const model = (raw as Raw)['model'];
  return {
    protocolVersion: version(raw),
    controlHz: int(raw, 'control_hz', 1),
    imageSchedule: {
      requestStride: int(schedule, 'request_stride', 1),
      imagesPerRequest: int(schedule, 'images_per_request', 1),
      imageStride: int(schedule, 'image_stride', 1),
      imageOnEveryCapture: bool(schedule, 'image_on_every_capture'),
    },
    play: {
      buttonThreshold: num(play, 'button_threshold'),
      cursorDeadzone: num(play, 'cursor_deadzone'),
      scrollThreshold: num(play, 'scroll_threshold'),
      scrollGain: num(play, 'scroll_gain'),
    },
    combine: { name, numbers: Object.fromEntries(Object.keys(numbers).map(key => [key, num(numbers, key)])) },
    allowedFeatures: features(raw, 'allowed_features'),
    model: model === undefined || model === null ? null : str(raw, 'model'),
  };
}

function actions(raw: Raw): Actions {
  const rows = field(raw, 'rows');
  if (!Array.isArray(rows) || rows.length === 0) throw new Error('actions carry no rows');
  const status = (raw as Raw)['step_status'];
  if (status !== undefined && status !== 'none' && status !== 'complete' && status !== 'impossible') throw new Error(`unknown step_status ${JSON.stringify(status)}`);
  const message: Actions = {
    sessionId: sessionId(str(raw, 'session_id')),
    rows: rows.map(row),
    firstFrameId: int(raw, 'first_frame_id'),
    readFrameId: int(raw, 'read_frame_id'),
    inferenceMs: num(raw, 'inference_ms'),
    stepStatus: status ?? null,
  };
  if (message.firstFrameId <= message.readFrameId) throw new Error(`first_frame_id ${message.firstFrameId} is not after read_frame_id ${message.readFrameId}`);
  return message;
}

/** One server message, or an error that says what is wrong with it. */
export function decode(bytes: Uint8Array): ServerMessage {
  const raw = unpack(bytes);
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw) || raw instanceof Uint8Array) throw new Error('a message must be a map');
  const type = raw['type'];
  try {
    switch (type) {
      case 'server_config': return { type, config: serverConfig(raw) };
      case 'view_set': return { type, capture: rect(raw, 'capture') };
      case 'view_refused': return { type, reason: str(raw, 'reason') };
      case 'warmup_done':
      case 'keepalive': return { type };
      case 'session_ready':
      case 'session_ended': return { type, sessionId: sessionId(str(raw, 'session_id')) };
      case 'obs_ack': return { type, sessionId: sessionId(str(raw, 'session_id')), frameId: int(raw, 'frame_id') };
      case 'actions': return { type, actions: actions(raw) };
      default: throw new Error(`unknown message type ${JSON.stringify(type)}`);
    }
  } catch (error) {
    throw new Error(`bad ${String(type)} message: ${error instanceof Error ? error.message : String(error)}`);
  }
}

/** The client plays step models that see an image of every capture (`require_step_model`). */
export function stepModelProblem(config: ServerConfig): string | null {
  if (config.allowedFeatures.length > 0) return `the server granted ${config.allowedFeatures.join(', ')}, which this client did not ask for`;
  if (config.combine.name !== 'play_steps') return `this client plays step models only, the server's combine rule is ${config.combine.name}`;
  if (!config.imageSchedule.imageOnEveryCapture) return 'this client plays models that read an image of every capture, the server\'s model does not';
  return null;
}
