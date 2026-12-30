/** A model that is always ready, behind the three APIs that agents call: what a turn takes is then theirs and ours. */

type Json = Record<string, any>;

/** A request of a conversation, with the end of what it holds. What an agent asks on the side, such as a title, is not one. */
export interface Asked { at: number; prompt: string; said?: number; cut?: number }

const WORDS = 24;
/** A prompt that ends with this word has an answer that goes on until it is stopped. */
export const ENDLESS = 'endless';
/** One that ends with this word has the agent run a command that does nothing, this many times, one after the other. Claude Code alone. */
export const CALLS = 'calls';
export const MANY_CALLS = 10;

/** The events of a whole answer: what comes before its words, one word, what comes after them. */
function anthropic(model: string): [Json[], (word: string) => Json, Json[]] {
  const usage = { input_tokens: 1000, cache_creation_input_tokens: 0, cache_read_input_tokens: 200, output_tokens: 1 };
  const message = { id: `msg_${crypto.randomUUID()}`, type: 'message', role: 'assistant', model, content: [], stop_reason: null, stop_sequence: null, usage };
  return [
    [{ type: 'message_start', message }, { type: 'content_block_start', index: 0, content_block: { type: 'text', text: '' } }],
    (text) => ({ type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text } }),
    [{ type: 'content_block_stop', index: 0 }, { type: 'message_delta', delta: { stop_reason: 'end_turn', stop_sequence: null }, usage: { output_tokens: 50 } }, { type: 'message_stop' }],
  ];
}

/** An answer that is a call. */
function call(model: string): [Json[], (word: string) => Json, Json[]] {
  const [[start], , after] = anthropic(model);
  const tool = { type: 'tool_use', id: `toolu_${crypto.randomUUID().replaceAll('-', '')}`, name: 'Bash', input: {} };
  const input = JSON.stringify({ command: 'true', description: 'Do nothing' });
  return [
    [start!, { type: 'content_block_start', index: 0, content_block: tool }],
    () => ({ type: 'content_block_delta', index: 0, delta: { type: 'input_json_delta', partial_json: input } }),
    after.map((event) => event.delta ? { ...event, delta: { ...event.delta, stop_reason: 'tool_use' } } : event),
  ];
}

/** Whether the last prompt still wants a command to run. */
function wantsCall(said: Json[]): boolean {
  const texts = (one: Json): string[] => typeof one.content === 'string' ? [one.content] : (one.content ?? []).map((part: Json) => String(part.text ?? ''));
  const last = said.findLastIndex((one) => one.role === 'user' && texts(one).some((text) => text.trimEnd().endsWith(CALLS)));
  const ran = said.slice(last + 1).flatMap((one) => Array.isArray(one.content) ? one.content : []).filter((part: Json) => part.type === 'tool_result');
  const isLast = !said.slice(last + 1).some((one) => one.role === 'assistant' && !(one.content ?? []).some((part: Json) => part.type === 'tool_use'));
  return last >= 0 && isLast && ran.length < MANY_CALLS;
}

function responses(model: string, text: string): [Json[], (word: string) => Json, Json[]] {
  const [id, item_id] = [`resp_${crypto.randomUUID()}`, `msg_${crypto.randomUUID()}`];
  const at = { item_id, output_index: 0, content_index: 0 };
  const response = { object: 'response', id, created_at: 0, model, status: 'in_progress', output: [] as Json[], error: null, incomplete_details: null, usage: null as Json | null };
  const part = (said: string): Json => ({ type: 'output_text', text: said, annotations: [] });
  const item = { type: 'message', role: 'assistant', id: item_id };
  const whole = { ...item, status: 'completed', content: [part(text)] };
  const usage = { input_tokens: 1200, input_tokens_details: { cached_tokens: 200 }, output_tokens: 50, output_tokens_details: { reasoning_tokens: 0 }, total_tokens: 1250 };
  return [
    [
      { type: 'response.created', response },
      { type: 'response.output_item.added', ...at, item: { ...item, status: 'in_progress', content: [] } },
      { type: 'response.content_part.added', ...at, part: part('') },
    ],
    (delta) => ({ type: 'response.output_text.delta', ...at, delta }),
    [
      { type: 'response.output_text.done', ...at, text },
      { type: 'response.output_item.done', ...at, item: whole },
      { type: 'response.completed', response: { ...response, status: 'completed', output: [whole], usage } },
    ],
  ];
}

function chat(model: string): [Json[], (word: string) => Json, Json[]] {
  const chunk = (delta: Json, finish_reason: string | null, usage: Json | null): Json => ({
    id: 'chat', object: 'chat.completion.chunk', created: 1, model, choices: [{ index: 0, delta, finish_reason }], usage,
  });
  return [[], (content) => chunk({ content }, null, null), [chunk({}, 'stop', { prompt_tokens: 1200, completion_tokens: 50, total_tokens: 1250 })]];
}

/** The same in one piece. */
function whole(path: string, model: string): Json {
  if (path.endsWith('/messages')) {
    return { ...anthropic(model)[0][0]!.message, content: [{ type: 'text', text: 'aside' }], stop_reason: 'end_turn' };
  }
  if (path.endsWith('/responses')) return responses(model, 'aside')[2].at(-1)!.response;
  return { id: 'chat', object: 'chat.completion', choices: [{ index: 0, message: { role: 'assistant', content: 'aside' }, finish_reason: 'stop' }], usage: { prompt_tokens: 10, completion_tokens: 1 } };
}

export interface Model { url: string; asked: Asked[]; stop: () => void }

/** One word every `pace` milliseconds, the first one at once. */
export function startModel(pace = 10): Model {
  const asked: Asked[] = [];
  const server = Bun.serve({
    port: 0, hostname: '127.0.0.1', idleTimeout: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      const body = await request.json().catch(() => ({})) as Json;
      if (request.method !== 'POST' || !/\/(messages|responses|chat\/completions)$/.test(path)) return Response.json({}, { status: 404 });
      if (body.stream !== true) return Response.json(whole(path, body.model));
      // Muse sends all of its tools as one group.
      const tools = Array.isArray(body.tools) ? body.tools.flatMap((tool: Json) => tool.tools ?? [tool]) : [];
      const isMain = tools.length > 1;
      const said = (body.messages ?? body.input ?? []) as Json[];
      const mine: Asked = { at: Date.now(), prompt: JSON.stringify(said.slice(-2)) };
      if (isMain) asked.push(mine);
      // It has to be the end of the last prompt: after a Stop, Boite quotes the prompt that was stopped before the next one.
      const prompt = said.filter((one) => one.role === 'user' && one.content?.length).at(-1)?.content ?? '';
      const texts = typeof prompt === 'string' ? [prompt] : (prompt as Json[]).map((part) => String(part.text ?? ''));
      const isEndless = isMain && texts.some((one) => one.trimEnd().endsWith(ENDLESS));
      const isCall = isMain && path.endsWith('/messages') && wantsCall(said);
      const words = isCall ? [''] : isMain ? Array.from({ length: WORDS }, (_, n) => `word${n} `) : ['aside'];
      const [before, word, after] = isCall ? call(body.model) : path.endsWith('/messages') ? anthropic(body.model)
        : path.endsWith('/responses') ? responses(body.model, words.join('')) : chat(body.model);
      let count = 0;
      const text = (event: Json): string => {
        // Muse asks again for an answer without these numbers.
        const whole = path.endsWith('/responses') ? { ...event, sequence_number: count++ } : event;
        return `${event.type ? `event: ${event.type}\n` : ''}data: ${JSON.stringify(whole)}\n\n`;
      };
      const stream = async function* (): AsyncGenerator<string> {
        try {
          yield before.map(text).join('');
          for (let n = 0; isEndless || n < words.length; n += 1) {
            if (n > 0) await Bun.sleep(pace);
            yield text(word(words[n % words.length]!));
          }
          mine.said = Date.now();
          yield after.map(text).join('') + (path.endsWith('/completions') ? 'data: [DONE]\n\n' : '');
        } finally {
          mine.cut ??= mine.said === undefined ? Date.now() : undefined;
        }
      };
      return new Response(stream() as unknown as ReadableStream, { headers: { 'content-type': 'text/event-stream' } });
    },
  });
  return { url: `http://127.0.0.1:${server.port}`, asked, stop: () => void server.stop(true) };
}
