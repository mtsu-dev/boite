import { AGENT_PICTURE_MAX_BYTES, AGENT_PICTURE_TYPES, RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from './client';

/** Imported pictures by avatar, as the core keeps them in its data folder (agents/pictures.ts). */
export class FakeAgentPictures {
  readonly #pictures = new Map<string, string>();
  /** Whether an `img:` avatar names a picture held here, as the core's `AgentPictures.has`. */
  has(avatar: string): boolean { return this.#pictures.has(avatar); }
  /** The picture's `data:` URL. */
  get(avatar: string): string | undefined { return this.#pictures.get(avatar); }
  /** The core's `agents.picture.put`: the same checks, and the same bytes give the same avatar. */
  put(dataUrl: unknown): { avatar: string } {
    const match = typeof dataUrl === 'string' ? /^data:(image\/[a-z]+);base64,([A-Za-z0-9+/]*={0,2})$/.exec(dataUrl) : null;
    if (!match || !(AGENT_PICTURE_TYPES as readonly string[]).includes(match[1]!)) {
      throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `dataUrl: expected data:<type>;base64,<bytes> with a type among ${AGENT_PICTURE_TYPES.join(', ')}`, data: { field: 'dataUrl' } });
    }
    const bytes = Math.floor(match[2]!.length * 3 / 4) - (match[2]!.match(/=+$/)?.[0].length ?? 0);
    if (bytes === 0 || bytes > AGENT_PICTURE_MAX_BYTES) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `dataUrl: the picture is ${bytes} bytes; expected 1 to ${AGENT_PICTURE_MAX_BYTES}`, data: { field: 'dataUrl' } });
    // The header must be the type it claims, as the core's fits() in agents/pictures.ts.
    let head = '';
    try { head = atob(match[2]!.slice(0, 16)); } catch { /* refused below */ }
    const fits = match[1] === 'image/png' ? head.startsWith('\x89PNG')
      : match[1] === 'image/jpeg' ? head.startsWith('\xff\xd8\xff')
        : match[1] === 'image/webp' ? head.startsWith('RIFF') && head.slice(8, 12) === 'WEBP'
          : /^GIF8[79]a/.test(head);
    if (!fits) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `dataUrl: the bytes are not a ${match[1]} image`, data: { field: 'dataUrl', expected: match[1] } });
    // Two FNV-1a passes stand in for the core's SHA-256: only "same bytes, same name" matters here.
    let a = 0x811c9dc5, b = 0x01000193;
    for (let i = 0; i < match[2]!.length; i++) { const code = match[2]!.charCodeAt(i); a = Math.imul(a ^ code, 0x01000193) >>> 0; b = Math.imul(b ^ code, 0x811c9dc5) >>> 0; }
    const avatar = `img:${a.toString(16).padStart(8, '0')}${b.toString(16).padStart(8, '0')}`;
    this.#pictures.set(avatar, dataUrl as string);
    return { avatar };
  }
}
