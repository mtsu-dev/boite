import type { MessagePart, Thread } from '../../packages/contracts/src/index.ts';

/** The conversation whose agent writes while `--work` reads and types in it. */
export const WORK = 't-work';
const TURN = 'turn-work', ANSWER = 'm-work-answer';
/** A token is about four letters. */
const TOKEN = 4;

/** `ClientEvents` of the interface measured: what a socket's frames go through before the store. */
interface Events {
  on(event: string, handler: (payload: unknown) => void): unknown;
  emit(event: string, payload: unknown): void;
}
interface WorkContext {
  threads: Map<string, Thread>;
  thread(id: string): Thread;
  emitToThread(threadId: string, event: string, payload: unknown): void;
}
type Text = Extract<MessagePart, { type: 'text' }>;
type Tool = Extract<MessagePart, { type: 'tool' }>;
/** What an agent does: what its answer holds when the person comes, and what each beat adds. */
interface Kind { parts(): MessagePart[]; beat(answer: Answer, at: number): void; rate: number }

const WORDS = 'the core keeps every row in its place while words come and a reader scrolls back to what was said before lunch'.split(' ');
const words = (from: number, count: number) => Array.from({ length: count }, (_, at) => WORDS[(from * 7 + at) % WORDS.length]).join(' ');

/** An answer as models write them: headings, paragraphs with marks, lists, a short block of code. */
function prose(at: number): string {
  const turn = at % 6;
  if (turn === 0) return `## Step ${at}: ${words(at, 4)}\n\n`;
  if (turn === 3) return `${[1, 2, 3, 4].map(item => `- **${words(at + item, 2)}**: ${words(at + item, 14)} \`file-${item}.ts\``).join('\n')}\n\n`;
  if (turn === 5) return `\`\`\`ts\nconst row${at} = rows.find(row => row.id === ${at});\nif (!row${at}) return null;\n\`\`\`\n\n`;
  return `${words(at, 30)}, see [the page](https://example.com/${at}) and \`lib/rows.ts:${at}\`. ${words(at + 3, 40)}.\n\n`;
}
const code = (at: number) => at === 0 ? '```ts\n' : `  const value${at} = compute(${at}, 'item ${at}', { deep: true }); // ${words(at, 4)}\n`;
const cells = (at: number) => at === 0 ? '| File | Lines | State |\n| --- | ---: | --- |\n' : `| \`src/module-${at}.ts\` | ${at * 13} | ${words(at, 6)} |\n`;

/** The first `count` chunks of a text. */
const start = (chunk: (at: number) => string, count: number) => Array.from({ length: count }, (_, at) => chunk(at)).join('');
const text = (value: string): Text => ({ type: 'text', text: value });

function tool(at: number, status: Tool['status']): Tool {
  const now = Date.now(), command = `rg "${words(at, 2)}" packages/ui/src --glob "*.ts" # ${at}`;
  return { type: 'tool', toolId: `tool-work-${at}`, name: 'Bash', input: { command }, output: status === 'done' ? `${words(at, 60)}\n`.repeat(4) : null, status, startedAt: now - 900, finishedAt: status === 'done' ? now : null };
}

/** A screenshot's weight in a PNG. */
function screen(seed: number): MessagePart {
  const canvas = Object.assign(document.createElement('canvas'), { width: 1440, height: 900 }), draw = canvas.getContext('2d')!;
  for (let at = 0; at < 6000; at++) {
    draw.fillStyle = `hsl(${(at * 37 + seed * 90) % 360} 40% ${20 + (at * 7) % 60}%)`;
    draw.fillRect((at * 193) % 1440, (at * 71) % 900, 40, 12);
  }
  return { type: 'image', mimeType: 'image/png', data: canvas.toDataURL('image/png').split(',')[1]!, alt: `Screen ${seed}` };
}

/** Says the chunks of a text a token at a time, from `from` on, in the last part. */
function says(chunk: (at: number) => string, from: number): Kind['beat'] {
  let left = '', next = from;
  return answer => {
    while (left.length < TOKEN) left += chunk(next++);
    answer.more(left.slice(0, TOKEN));
    left = left.slice(TOKEN);
  };
}

const writes = (chunk: (at: number) => string, count: number, rate: number): Kind => ({ rate, parts: () => [text(start(chunk, count))], beat: says(chunk, count) });
const line = (at: number) => `line ${at} of a long output: ${words(at, 5)}\n`;

const kinds: Record<string, () => Kind> = {
  /** 30,000 characters in, as a long answer is. */
  answer: () => writes(prose, 130, 50),
  'answer-fast': () => writes(prose, 130, 400),
  /** The same, where nothing was said before. */
  'answer-new': () => writes(prose, 0, 400),
  code: () => writes(code, 1800, 400),
  table: () => writes(cells, 170, 200),
  /** A command that prints 10,000 lines: the core shows the end of it, 32 KB at most, as often as `pace` lets it. */
  output: () => {
    let printed = 700;
    const tail = () => { const lines = Array.from({ length: 700 }, (_, at) => line(printed - 700 + at)).join(''); return lines.slice(-32 * 1024); };
    return { rate: 0.5, parts: () => [text(start(prose, 6)), { ...tool(0, 'running'), output: tail() }], beat: answer => { printed += 1500; answer.put({ ...tool(0, 'running'), output: tail(), outputDeferred: true }); } };
  },
  /** A turn of 300 calls and what the agent says between them. */
  tools: () => ({
    rate: 20, parts: () => Array.from({ length: 300 }, (_, at) => at % 12 === 11 ? text(`${words(at, 24)}.`) : tool(at, 'done')),
    beat: (answer, at) => {
      if (at % 12 === 11) return;
      if (at % 12 === 10) answer.add(text(`${words(at, 24)}.`));
      else if (at % 2) answer.put(tool(400 + at - 1, 'done'));
      else answer.add(tool(400 + at, 'running'));
    },
  }),
  pictures: () => {
    const say = says(prose, 12);
    // Drawn before anything is watched: their own cost is not the page's.
    const next = Array.from({ length: 8 }, (_, at) => screen(12 + at));
    return {
      rate: 50, parts: () => [...Array.from({ length: 12 }, (_, at) => [text(start(prose, 2)), screen(at)]).flat(), text(start(prose, 12))],
      beat: (answer, at) => {
        if (at % 100 !== 99) return say(answer, at);
        answer.add(next[(at - 99) / 100 % next.length]!);
        answer.add(text(''));
      },
    };
  },
};

class Answer {
  constructor(private readonly ctx: WorkContext, private readonly events: Events) {
    for (const event of ['message.delta', 'message.part']) events.on(event, payload => ctx.emitToThread(WORK, event, payload));
  }
  get #parts() { return this.ctx.thread(WORK).messages.at(-1)!.parts; }
  #send(event: string, payload: object) { this.events.emit(event, { threadId: WORK, messageId: ANSWER, partIndex: this.#parts.length - 1, ...payload }); }
  more(value: string) { (this.#parts.at(-1) as Text).text += value; this.#send('message.delta', { text: value }); }
  put(part: MessagePart) { this.#parts[this.#parts.length - 1] = part; this.#send('message.part', { part: { ...part } }); }
  add(part: MessagePart) { this.#parts.push(part); this.#send('message.part', { part: { ...part } }); }
}

/** One message for each beat, whatever the page is busy with, as a socket brings them. */
const CLOCK = `let timer; onmessage = ({ data: rate }) => {
  clearInterval(timer);
  let sent = 0; const from = performance.now();
  timer = setInterval(() => { for (const due = (performance.now() - from) * rate / 1000; sent < due; sent++) postMessage(sent); }, 1);
};`;

/** Runs only in the benchmark bundle. `?work=<kind>` adds the conversation, and `__work` makes its agent write. */
export function seedWork(ctx: WorkContext, sample: () => Thread, events: Events): void {
  const name = new URLSearchParams(location.search).get('work');
  if (!name) return;
  const made = Object.hasOwn(kinds, name) ? kinds[name] : undefined;
  if (typeof made !== 'function') throw new Error(`?work=${name}: expected one of ${Object.keys(kinds).join(', ')}`);
  const kind = made(), at = Date.now() - 60_000, history = sample();
  const turn = { id: TURN, threadId: WORK, status: 'running' as const, queuedAt: at, startedAt: at, finishedAt: null, usage: null, error: null };
  ctx.threads.set(WORK, {
    ...history, id: WORK, title: 'Work', pinned: true, status: 'running', sessionId: 'work-session', updatedAt: Date.now(),
    turns: [...history.turns.map(one => ({ ...one, threadId: WORK })), turn],
    messages: [
      ...history.messages.map(one => ({ ...one, threadId: WORK })),
      { id: 'm-work-prompt', threadId: WORK, turnId: TURN, role: 'user', parts: [text('Go through all of it.')], state: 'complete', createdAt: at },
      { id: ANSWER, threadId: WORK, turnId: TURN, role: 'assistant', parts: kind.parts(), state: 'streaming', createdAt: at },
    ],
  });
  const answer = new Answer(ctx, events), clock = new Worker(URL.createObjectURL(new Blob([CLOCK], { type: 'text/javascript' })));
  let beats = 0;
  clock.onmessage = () => kind.beat(answer, beats++);
  Object.assign(globalThis, { __work: { start: () => clock.postMessage(kind.rate), stop: () => clock.postMessage(0), beats: () => beats } });
}
