// What a script of `boite browser run` has in scope. It runs in a blank page that nobody sees, and does nothing by
// itself: each step is an action, or the words of a command, which the command line performs and answers.
const waiting = new Map();
let asked = [], steps = 0, ring = () => {}, over = null, isDone = false;

// A page without an address is no secure place, and has no such function. A blob goes by such a name.
crypto.randomUUID ??= () => URL.createObjectURL(new Blob()).slice(-36);

class StepError extends Error {
  constructor(where, reason) { super(reason); this.where = where; }
}
const tell = ask => { asked.push(ask); ring(); };
const LATE = 'the script had ended before this: await each step, and loop with for...of, as forEach waits for none';
/** One step. `label` is what is printed of it: never a text, which can be a password. */
const step = (label, what) => new Promise((done, fail) => {
  const id = ++steps;
  if (isDone) return fail(new StepError(`step ${id}, ${label}`, LATE));
  waiting.set(id, answer => 'error' in answer ? fail(new StepError(`step ${id}, ${label}`, answer.error)) : done(answer.reply));
  tell({ id, label, ...what });
});
const act = (label, kind, given = {}) => step(label, { action: { kind, ...given } });
const value = (label, kind, given) => act(label, kind, given).then(reply => reply.value);
const one = (kind, name = kind, more = {}) => selector => value(`${name} ${selector}`, kind, { selector, ...more });
const typed = kind => (selector, text) => value(`${kind} ${selector}`, kind, { selector, text: String(text) });
const history = direction => () => value(direction, 'history', { direction });
const shown = one => typeof one === 'string' ? one : JSON.stringify(one) ?? String(one);
const said = to => (...values) => tell({ to, text: values.map(shown).join(' ') });

const FETCH = async (url, init, most) => {
  const response = await fetch(url, init), decoder = new TextDecoder(), reader = response.body?.getReader();
  const out = { status: response.status, ok: response.ok, url: response.url, headers: Object.fromEntries(response.headers) };
  let text = '';
  for (let part; reader && text.length <= most && !(part = await reader.read()).done;) text += decoder.decode(part.value, { stream: true });
  if (text.length > most) { reader.cancel().catch(() => {}); return { ...out, text: text.slice(0, most), truncated: true }; }
  if (/json/i.test(response.headers.get('content-type') ?? '') || /^\s*[[{]/.test(text)) try { return { ...out, json: JSON.parse(text) }; } catch {}
  return { ...out, text };
};
/** The longest expression a page takes. */
const SENT = 32000;
const SCROLL = { up: [0, -1], down: [0, 1], left: [-1, 0], right: [1, 0] };
const refuse = why => { throw new Error(why); };

const page = {
  open: (url, { profile } = {}) => act(`open ${url}`, 'open', { url, reuse: true, profile }).then(({ tabId, url, title }) => ({ tabId, url, title })),
  goto: url => value(`goto ${url}`, 'navigate', { url }),
  snapshot: ({ interactive, compact, urls, depth, selector } = {}) => value('snapshot', 'snapshot', { interactive, compact, urls, depth, selector }).then(told => told.text),
  click: one('click'), dblclick: one('click', 'dblclick', { count: 2 }), hover: one('hover'), focus: one('focus'), check: one('check'), uncheck: one('uncheck'),
  scrollIntoView: one('scrollintoview', 'scrollIntoView'), fill: typed('fill'), type: typed('type'),
  select: (selector, ...values) => value(`select ${selector}`, 'select', { selector, values: values.flat().map(String) }),
  press: key => value(`press ${key}`, 'press', { key }),
  scroll: async (way = 'down', far = 300, { selector } = {}) => {
    const [x, y] = SCROLL[way] ?? refuse('page.scroll takes up, down, left or right');
    return value(`scroll ${way}`, 'scroll', { x: x * far, y: y * far, selector });
  },
  wait: async (what, { timeout } = {}) => {
    const label = `wait ${typeof what === 'object' ? JSON.stringify(what, (_, given) => typeof given === 'function' ? 'function' : given) : what}`;
    if (typeof what === 'number') return value(label, 'wait', { ms: what });
    if (typeof what === 'string') return value(label, 'wait', { selector: what, timeoutMs: timeout });
    const { text, url, fn, load, timeout: own } = what ?? refuse('page.wait takes a target, a number of milliseconds or { text, url, fn, load, timeout }');
    return value(label, 'wait', { text, url, load, fn: typeof fn === 'function' ? `(${fn})()` : fn, timeoutMs: own ?? timeout });
  },
  get: (what, selector, name) => value(`get ${[what, selector].filter(Boolean).join(' ')}`, 'get', { what, selector, name }),
  is: (what, selector) => value(`is ${what} ${selector}`, 'get', { what, selector }),
  eval: (code, ...values) => value('eval', 'evaluate', { expression: typeof code === 'function' ? `(${code})(...${JSON.stringify(values)})` : String(code) }),
  back: history('back'), forward: history('forward'), reload: history('reload'),
  screenshot: path => step('screenshot', { action: { kind: 'screenshot' }, output: path }).then(reply => reply.path),
  dialog: (decision, text) => value(`dialog ${decision}`, 'dialog', { decision, text }),
  tabs: () => value('tabs', 'status').then(told => told.tabs),
  tab: id => step(`tab ${id}`, { action: { kind: 'activate' }, tab: id }).then(() => {}),
  fetch: async (url, init = {}) => {
    const label = `fetch ${(init.method ?? 'GET').toUpperCase()} ${String(url).split(/[?#]/)[0]}`, id = steps + 1;
    const refuse = why => { throw new StepError(`step ${id}, ${label}`, why); };
    if (init.body !== undefined && typeof init.body !== 'string') refuse('page.fetch takes a string body: JSON.stringify(value) for JSON');
    const expression = `(${FETCH})(${JSON.stringify(String(url))}, ${JSON.stringify(init)}, 2000000)`;
    if (expression.length > SENT) refuse(`page.fetch sends at most ${SENT} characters of address, headers and body, this one ${expression.length}: build a longer body in the page and send it from page.eval`);
    const answer = await value(label, 'evaluate', { expression });
    if (answer?.url) tell({ to: 'site', text: answer.url });
    const why = answer?.text ?? (answer?.json === undefined ? '' : shown(answer.json));
    if (!(answer?.status < 400)) throw new StepError(`step ${id}, ${label}`, `HTTP ${answer?.status ?? '?'}${why && `: ${why.slice(0, 300)}`}`);
    return answer;
  },
  // Its first words only: what follows can be a password.
  command: (...words) => step(words.slice(0, 2).join(' '), { words: words.map(String) }),
};

const scope = { page, console: { log: said('out'), info: said('out'), warn: said('err'), error: said('err') }, sleep: ms => new Promise((done, fail) => isDone ? fail(new Error(LATE)) : setTimeout(done, ms)) };
const Body = Object.getPrototypeOf(async () => {}).constructor;
/** The line of the script an error comes from: a function made of a text has lines of its own above it. */
const lineOf = (error, name) => { const at = String(error?.stack).split(name + ':')[1]; return at ? parseInt(at) - 2 : null; };

/** What stopped a script, with the way out where it asked for what only a program or a page of the site has. */
const told = why => {
  const isOfPrograms = /\b(require|module|exports|process|Buffer|Bun|Deno|global|__dirname|__filename) is not defined|import statement|module specifier|imported module/;
  if (isOfPrograms.test(why)) return `${why}. A script has page, args, console, sleep and what a web page has, nothing of Node or Bun: read files and start programs from your own shell, and pass what the script needs as args`;
  return why === 'Failed to fetch' ? `${why}. A script has no site of its own: page.fetch(url) sends it from the open page` : why;
};

/** What a script returns, as JSON has it: Chrome itself would make a date an object with nothing in it. */
const plain = one => { const text = JSON.stringify(one); return text === undefined ? String(one) : JSON.parse(text); };

/** Once the page has told each failure that nobody listens to: it does so in turn, and one of ours is the last. */
const heard = () => new Promise(heard => setTimeout(() => Promise.reject({ heard })));

// Called by the text that `run.rs` puts after this one, as `next` is.
// oxlint-disable-next-line no-unused-vars
function start(source, name, args) {
  let body;
  try { body = new Body('page', 'args', 'console', 'sleep', `${source}\n//# sourceURL=${name}`); }
  catch (error) { over = { over: true, steps, parse: told(error.message) }; return; }
  const stop = error => {
    if (over?.error) return;
    const line = lineOf(error, name);
    over = { over: true, steps, where: error?.where ?? (line ? `${name} line ${line}` : name), error: error?.where ? error.message : told(error?.message ?? String(error)) };
    // What it printed is still told, and no step is taken any more.
    isDone = true;
    asked = asked.filter(ask => ask.to);
    ring();
  };
  // A step that nobody awaits stops it too when it fails, and so does what a timer throws.
  addEventListener('unhandledrejection', ({ reason }) => reason?.heard ? reason.heard() : stop(reason));
  addEventListener('error', ({ error, message }) => stop(error ?? message));
  body(page, args, scope.console, scope.sleep).then(async result => {
    isDone = true;
    await heard();
    over ??= { over: true, steps, result: result === undefined ? result : plain(result) };
    ring();
  }).catch(stop);
}
/** Takes what the last steps gave, and returns what the script asks next, or how it ended. */
// oxlint-disable-next-line no-unused-vars
async function next(answers, patience) {
  for (const answer of answers) { waiting.get(answer.id)?.(answer); waiting.delete(answer.id); }
  if (isDone || answers.some(answer => 'error' in answer)) await heard();
  if (!asked.length && !over) await new Promise(done => { ring = done; setTimeout(done, patience); });
  return asked.length ? { asks: asked.splice(0) } : over ?? { asks: [] };
}
