import { DSH_AUTO_MODEL, DSH_GATEWAY_ROUTE } from '@boite/contracts';
import { titleInput } from '../../titles.ts';
import type { SideQuestionContext, TitleContext } from '../types.ts';
import { relay } from './relay.ts';

/** Tool-free requests use the same relay, without opening or advancing a session. */
export async function oneShot(ctx: SideQuestionContext | TitleContext): Promise<string> {
  const side = 'signal' in ctx;
  const signal = side ? ctx.signal : AbortSignal.timeout(30000);
  const endpoint = relay(ctx.accountEnv, 'dsh-one-shot-' + crypto.randomUUID(), (side ? ctx.thread.model : ctx.model) ?? DSH_AUTO_MODEL);
  try {
    const content = [
      ...(!side && ctx.attachments ? ctx.attachments.map(image => ({ type: 'image_url', image_url: { url: 'data:' + image.mimeType + ';base64,' + image.data } })) : []),
      { type: 'text', text: side ? ctx.prompt : titleInput(ctx) },
    ];
    // Unset, the source uses its own: not every one takes the same levels.
    const effort = side ? ctx.thread.effort : null;
    const response = await fetch(endpoint.baseURL + '/chat/completions', {
      method: 'POST', signal, headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ model: DSH_GATEWAY_ROUTE, messages: [{ role: 'user', content }],
        thinking: { type: effort === 'off' ? 'disabled' : 'enabled' },
        ...(effort && effort !== 'off' ? { reasoning_effort: effort } : {}), stream: false }),
    });
    if (!response.ok) throw Error('dsh: Douane returned ' + response.status);
    const result = await response.json() as { choices?: { message?: { content?: string } }[] };
    const text = result.choices?.[0]?.message?.content;
    if (typeof text !== 'string' || !text.trim()) throw Error('dsh returned no answer');
    return text.trim();
  } finally { await endpoint.close(); }
}
