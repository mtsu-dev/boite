// What a script of `boite browser run` has in scope. It runs in a blank page that nobody sees, and does nothing by
// itself: each step is the words of a command, which the command line performs and answers.
const asked = [], waiting = new Map();
let steps = 0, ring = () => {}, over = null;

class StepError extends Error {
  constructor(where, reason) { super(reason); this.where = where; }
}
const tell = ask => { asked.push(ask); ring(); };
/** One command in the words of `boite browser`. `label` is what is printed of it: never a text, which can be a password. */
const step = (label, words) => new Promise((done, fail) => {
  const id = ++steps;
  waiting.set(id, answer => 'error' in answer ? fail(new StepError(`step ${id}, ${label}`, answer.error)) : done(answer.reply));
  tell({ id, label, words: words.map(String) });
});
const value = (label, ...words) => step(label, words).then(reply => reply.value);
const one = (command, name = command) => target => value(`${name} ${target}`, command, target);
const shown = one => typeof one === 'string' ? one : JSON.stringify(one) ?? String(one);
const said = to => (...values) => tell({ to, text: values.map(shown).join(' ') });

const FETCH = async (url, init, most) => {
  const response = await fetch(url, init), decoder = new TextDecoder(), reader = response.body?.getReader();
  const out = { status: response.status, ok: response.ok, url: response.url, headers: Object.fromEntries(response.headers) };
  let text = '';
  for (let part; reader && text.length <= most && !(part = await reader.read()).done;) text += decoder.decode(part.value, { stream: true });
  if (text.length > most) { reader.cancel().catch(() => {}); return { ...out, text: text.slice(0, most), truncated: true }; }
  try { return { ...out, json: JSON.parse(text) }; } catch { return { ...out, text }; }
};

const page = {
  open: (url, { profile } = {}) => step(`open ${url}`, ['open', ...profile ? ['--profile', profile] : [], url]).then(({ tabId, url, title }) => ({ tabId, url, title })),
  goto: one('goto'),
  snapshot: ({ interactive, compact, urls, depth, selector } = {}) => value('snapshot', 'snapshot', '--full', ...interactive ? ['-i'] : [], ...compact ? ['-c'] : [], ...urls ? ['-u'] : [], ...depth === undefined ? [] : ['-d', depth], ...selector === undefined ? [] : ['-s', selector]).then(told => told.text),
  click: one('click'), dblclick: one('dblclick'), hover: one('hover'), focus: one('focus'), check: one('check'), uncheck: one('uncheck'),
  scrollIntoView: one('scrollintoview', 'scrollIntoView'),
  fill: (target, text) => value(`fill ${target}`, 'fill', target, text),
  type: (target, text) => value(`type ${target}`, 'type', target, text),
  select: (target, ...values) => value(`select ${target}`, 'select', target, ...values.flat()),
  press: one('press'),
  scroll: (way = 'down', far = 300, { selector } = {}) => value(`scroll ${way}`, 'scroll', way, far, ...selector ? ['--selector', selector] : []),
  wait: (what, { timeout } = {}) => {
    const options = what && typeof what === 'object' ? { timeout, ...what } : { timeout };
    if (typeof options.fn === 'function') options.fn = `(${options.fn})()`;
    const words = Object.entries(options).filter(([, given]) => given !== undefined).flatMap(([name, given]) => [`--${name}`, given]);
    return value(`wait ${typeof what === 'object' ? JSON.stringify(what) : what}`, 'wait', ...typeof what === 'object' ? [] : [what], ...words);
  },
  get: (what, ...target) => value(`get ${[what, ...target].join(' ')}`, 'get', what, ...target),
  is: (what, target) => value(`is ${what} ${target}`, 'is', what, target),
  eval: (code, ...values) => value('eval', 'eval', typeof code === 'function' ? `(${code})(...${JSON.stringify(values)})` : code),
  back: () => value('back', 'back'), forward: () => value('forward', 'forward'), reload: () => value('reload', 'reload'),
  screenshot: path => step('screenshot', ['screenshot', ...path ? [path] : []]).then(reply => reply.path),
  dialog: (decision, ...text) => value(`dialog ${decision}`, 'dialog', decision, ...text),
  tabs: () => value('tabs', 'status').then(told => told.tabs),
  tab: id => step(`tab ${id}`, ['tab', id]).then(() => {}),
  fetch: async (url, init = {}) => {
    if (init.body !== undefined && typeof init.body !== 'string') throw new Error('page.fetch takes a text as its body: JSON.stringify(value) for JSON');
    const label = `fetch ${(init.method ?? 'GET').toUpperCase()} ${String(url).split(/[?#]/)[0]}`, id = steps + 1;
    const answer = await value(label, 'eval', `(${FETCH})(${JSON.stringify(String(url))}, ${JSON.stringify(init)}, 2000000)`);
    if (answer.status >= 400) throw new StepError(`step ${id}, ${label}`, `HTTP ${answer.status}: ${shown(answer.text ?? answer.json).slice(0, 300)}`);
    return answer;
  },
  // Its first words only: what follows can be a password.
  command: (...words) => step(words.slice(0, 2).join(' '), words[0] === 'snapshot' ? [...words, '--full'] : words),
};

const scope = { page, console: { log: said('out'), info: said('out'), warn: said('err'), error: said('err') }, sleep: ms => new Promise(done => setTimeout(done, ms)) };
const Body = Object.getPrototypeOf(async () => {}).constructor;
/** The line of the script an error comes from: a function made of a text has lines of its own above it. */
const lineOf = (error, name) => { const at = String(error?.stack).split(name + ':')[1]; return at ? parseInt(at) - 2 : null; };

// Called by the text that `run.rs` puts after this one, as `next` is.
// oxlint-disable-next-line no-unused-vars
function start(source, name, args) {
  const body = new Body('page', 'args', 'console', 'sleep', `${source}\n//# sourceURL=${name}`);
  body(page, args, scope.console, scope.sleep).then(
    result => { over = { over: true, steps, result }; },
    error => { const line = lineOf(error, name); over = { over: true, steps, where: error?.where ?? (line ? `${name} line ${line}` : name), error: error?.message ?? String(error) }; },
  ).finally(() => ring());
}
/** Takes what the last steps gave, and returns what the script asks next, or how it ended. */
// oxlint-disable-next-line no-unused-vars
async function next(answers, patience) {
  for (const answer of answers) { waiting.get(answer.id)?.(answer); waiting.delete(answer.id); }
  if (!asked.length && !over) await new Promise(done => { ring = done; setTimeout(done, patience); });
  return asked.length ? { asks: asked.splice(0) } : over ?? { asks: [] };
}
