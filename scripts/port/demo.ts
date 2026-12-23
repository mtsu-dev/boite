/**
 * A core whose conversations are invented, to look at the window with: a corrected bug, a team of 8 that works, one of
 * 20 that is done, a turn of two hours, one that was cut, one that runs now, and one of a thousand messages.
 *
 *     bun scripts/port/demo.ts <empty folder> [--core target/debug/boite] [--ui <built page>]
 *
 * It ends with the core, on Ctrl+C, and says how to open the window and the page on the same conversations.
 */
import { Database } from 'bun:sqlite';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { deflateSync } from 'node:zlib';

const { values, positionals } = parseArgs({ allowPositionals: true, options: { core: { type: 'string', default: 'target/debug/boite' }, ui: { type: 'string', default: '' } } });
if (positionals[0] === undefined) throw new Error('usage: bun scripts/port/demo.ts <empty folder>');
const HOME = resolve(positionals[0]);
const SITE = join(HOME, 'cyclade');
mkdirSync(SITE, { recursive: true });

// Only a folder of its own: no login, no setting and no token of this machine.
const env = { PATH: process.env.PATH, HOME, USERPROFILE: HOME, BOITE_DATA_DIR: join(HOME, 'data'), BOITE_ECHO: '1', BOITE_UI_DIR: values.ui };
const core = Bun.spawn([resolve(values.core), 'core', '--port', '0'], { env, stdout: 'pipe', stderr: 'inherit' });
for await (const _said of core.stdout) break;

const db = new Database(join(HOME, 'data', 'boite.db'));
db.exec('PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON');
const account = (db.query("SELECT id FROM accounts WHERE provider = 'echo'").get() as { id: string }).id;
const now = Date.now();
/** An id as the core makes them: 24 characters, the first of which say of what. */
const id = (kind: 'prj' | 'thr' | 'trn' | 'msg' | 'req' | 'tool'): string => `${kind}_${Bun.randomUUIDv7('hex').slice(-23 + kind.length)}`;
const put = (table: string, data: { id: string }): unknown => db.query(`INSERT INTO ${table} (id, data) VALUES (?, ?)`).run(data.id, JSON.stringify(data));
const document = (name: string, data: unknown): unknown => db.query('INSERT OR REPLACE INTO documents VALUES (?, ?)').run(name, JSON.stringify(data));

const project = id('prj');
put('projects', { id: project, name: 'cyclade', path: SITE, createdAt: now, repository: false } as { id: string });

/** What an agent does: a thought, a file it reads or writes, a command, which fails or waits for a person first. */
type Step = [seconds: number, does: 'think' | 'read' | 'edit' | 'run', what: string, more?: string | number | [string, string], end?: 'failed' | 'ask' | false];
type Part = Record<string, unknown>;

/** The call or the thought of a step. One without an end goes on. */
function part([, does, what, more, end]: Step, startedAt: number, finishedAt?: number): Part {
  const times = { startedAt, finishedAt };
  if (does === 'think') return { type: 'thinking', text: what, ...times };
  const failed = end === 'failed';
  const base = { type: 'tool', toolId: id('tool'), output: null as string | null, status: finishedAt === undefined ? 'running' : failed ? 'error' : 'done', ...times };
  if (does === 'read') return { ...base, name: 'Read', input: { file_path: what }, output: Array.from({ length: Number(more ?? 40) }, (_, line) => `${line + 1}\tconst ligne${line + 1} = ${line * 7};`).join('\n'), deed: 'read', lines: Number(more ?? 40) };
  if (does === 'run') return { ...base, name: 'Bash', input: { command: what }, output: (more as string | undefined) ?? '', exitCode: failed ? 1 : 0, deed: 'command' };
  const [oldText, newText] = Array.isArray(more) ? more : ['', Array.from({ length: Number(more ?? 12) }, (_, line) => `export const valeur${line} = ${line};`).join('\n')];
  const lines = (oldText ? oldText.split('\n').length : 0) + newText.split('\n').length;
  return { ...base, name: 'Edit', input: { file_path: what, old_string: oldText, new_string: newText }, documents: [{ kind: 'diff', path: join(SITE, what), oldText, newText }], deed: 'edit', lines };
}

function say(threadId: string, turnId: string, role: 'user' | 'assistant', createdAt: number, parts: Part[], state = 'complete'): string {
  const message = { id: id('msg'), threadId, turnId, role, state, createdAt };
  const seq = Number(db.query('INSERT INTO messages (data) VALUES (?)').run(JSON.stringify(message)).lastInsertRowid);
  for (const [index, one] of parts.entries()) db.query('INSERT INTO parts (message, idx, head) VALUES (?, ?, ?)').run(seq, index, JSON.stringify(one));
  return message.id;
}

interface Turn {
  /** How many seconds ago it began. */
  ago: number;
  asks: string;
  steps: Step[];
  answer?: string | Part[];
  status?: 'done' | 'running' | 'error';
  error?: string;
}

function conversation(title: string, turns: Turn[], more: Record<string, unknown> = {}): string {
  const threadId = id('thr');
  const choice = { providerId: 'echo', accountId: account, model: null, effort: null, speed: null, permissionMode: 'default', sessionId: null, sessionGeneration: 0, selectionVersion: 0 };
  const last = turns.at(-1) as Turn;
  const [begun, status] = [now - last.ago * 1000, last.status ?? 'done'];
  const running = status === 'running' ? { status, runningSince: begun } : { status: status === 'error' ? 'error' : 'idle' };
  const at = { createdAt: now - (turns[0] as Turn).ago * 1000, updatedAt: begun + last.steps.reduce((sum, [seconds]) => sum + seconds * 1000, 0) };
  put('threads', { id: threadId, projectId: project, title, titleSource: 'user', ...choice, cwd: SITE, branch: null, unread: false, archived: false, pinned: false, ...at, ...running, ...more } as { id: string });
  for (const turn of turns) {
    const turnId = id('trn');
    const startedAt = now - turn.ago * 1000;
    const live = turn.status === 'running';
    let time = startedAt;
    const parts = turn.steps.flatMap((step, index) => {
      const from = time;
      time += step[0] * 1000;
      const done = part(step, from, live && index === turn.steps.length - 1 ? undefined : time);
      if (step[1] !== 'run' || step[4] !== 'ask') return [done];
      // It asks as soon as it calls, and waits for most of the time that the call takes.
      return [done, { type: 'permission', requestId: id('req'), toolName: 'Bash', decision: 'allow', startedAt: from, finishedAt: time - 4000 }];
    });
    put('turns', { id: turnId, threadId, status: turn.status ?? 'done', queuedAt: startedAt, startedAt, finishedAt: live ? null : time, usage: null, error: turn.error ?? null, execution: choice } as { id: string });
    say(threadId, turnId, 'user', startedAt, [{ type: 'text', text: turn.asks }]);
    if (parts.length > 0) say(threadId, turnId, 'assistant', startedAt, parts, live ? 'streaming' : 'complete');
    const answer = typeof turn.answer === 'string' ? [{ type: 'text', text: turn.answer }] : (turn.answer ?? []);
    if (turn.error !== undefined) answer.push({ type: 'error', message: turn.error });
    if (answer.length > 0) say(threadId, turnId, 'assistant', time, answer);
  }
  return threadId;
}

/** A turn of so many seconds, always the same for the same name. */
function work(name: string, seconds: number): Step[] {
  const files = ['src/paiement/recu.ts', 'src/paiement/panier.ts', 'tests/panier.test.ts', 'src/courriels/merci.ts', 'db/schema.sql'];
  const thoughts = ['Je garde le comportement actuel pour les anciennes réservations.', 'Le total doit rester en centimes jusqu’au bout.', 'Ce test dépendait de l’ordre des fichiers.'];
  let seed = Bun.hash.crc32(name);
  const pick = (below: number): number => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0) % 65521 % below;
  const steps: Step[] = [];
  for (let left = seconds; left > 0; left -= (steps.at(-1) as Step)[0]) {
    const [long, file] = [Math.min(left, 3 + pick(Math.max(6, Math.floor(seconds / 14)))), files[pick(files.length)] as string];
    const turn = pick(10);
    if (turn < 2) steps.push([long, 'think', thoughts[pick(thoughts.length)] as string]);
    else if (turn < 4) steps.push([long, 'read', file, 20 + pick(300)]);
    else if (turn < 7) steps.push([long, 'edit', file, 2 + pick(60)]);
    else steps.push([long, 'run', `pnpm vitest run ${file.split('/')[1]}`, `${20 + pick(40)} tests réussis`, turn === 9 && pick(3) === 0 && 'failed']);
  }
  return steps;
}

/** A picture of a station: a sky, a road and a row of bikes. */
function picture(width: number, height: number): Buffer {
  const chunk = (kind: string, data: Buffer): Buffer => {
    const body = Buffer.concat([Buffer.from(kind), data]);
    const frame = Buffer.alloc(body.length + 8);
    frame.writeUInt32BE(data.length, 0);
    body.copy(frame, 4);
    frame.writeUInt32BE(Bun.hash.crc32(body), body.length + 4);
    return frame;
  };
  const rows = Buffer.alloc(height * (1 + width * 3));
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const wheel = Math.abs(Math.hypot((x % 90) - 45, y - height * 0.66) - 26) < 4;
      const [red, green, blue] = wheel ? [17, 128, 138] : y > height * 0.78 ? [214, 206, 190] : [226 - y / 9, 238 - y / 14, 246];
      rows.set([red as number, green as number, blue as number], y * (1 + width * 3) + 1 + x * 3);
    }
  }
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'), chunk('IHDR', head), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0))]);
}

const BEFORE = `if (!(await disponible(velo, debut))) {
  throw new Indisponible(velo);
}
await db.insert(reservations, { velo, debut });`;
const AFTER = `return transaction(async (tx) => {
  await tx.verrouiller('velo', velo);
  if (!(await tx.disponible(velo, debut))) {
    throw new Indisponible(velo);
  }
  return tx.insert(reservations, { velo, debut });
});`;
const MIGRATION = `alter table reservations
  add constraint creneau_unique
  exclude using gist (velo with =, creneau with &&);`;
const TEST = `const [a, b] = await Promise.all([
  creer({ velo: 12, debut: h14 }),
  creer({ velo: 12, debut: h14 }),
]);
expect([a, b].filter(Boolean)).toHaveLength(1);`;
const written: Record<string, string> = {
  'src/reservations/creer.ts': `import { transaction } from '../db/transaction';\n\n${AFTER}\n`,
  'db/migrations/014_creneau_unique.sql': MIGRATION,
  'tests/reservations.test.ts': TEST,
  'CHANGELOG.md': 'Deux personnes ne peuvent plus réserver le même vélo.',
};
for (const [path, text] of Object.entries(written)) {
  mkdirSync(dirname(join(SITE, path)), { recursive: true });
  writeFileSync(join(SITE, path), text);
}

const looks: Step[] = [
  [3, 'think', 'Je cherche qui lit la disponibilité.'],
  [2, 'read', 'src/reservations/index.ts', 6],
  [3, 'read', 'src/reservations/creer.ts', 118],
  [3, 'think', 'Une seule vérification, juste avant l’écriture.'],
];
const corrects: Step[] = [
  [9, 'think', 'Deux clics au même instant lisent la même disponibilité avant que l’un des deux n’écrive.'],
  [3, 'read', 'src/reservations/creer.ts', 118],
  [2, 'read', 'db/schema.sql', 57],
  [11, 'think', 'La vérification et l’écriture ne sont pas dans la même transaction.'],
  [8, 'run', 'pnpm test reservations', '41 tests réussis en 6,2 s'],
  [14, 'edit', 'tests/reservations.test.ts', ['', TEST]],
  [7, 'run', 'pnpm test reservations', '1 échec attendu : deux réservations pour le vélo 12 à 14 h', 'failed'],
  [12, 'think', 'Le test échoue comme prévu. Une contrainte en base vaut mieux qu’un verrou dans le code.'],
  [2, 'read', 'src/db/transaction.ts', 64],
  [31, 'edit', 'src/reservations/creer.ts', [BEFORE, AFTER]],
  [9, 'edit', 'db/migrations/014_creneau_unique.sql', ['', MIGRATION]],
  [52, 'run', 'pnpm db:migrate', '014_creneau_unique appliquée', 'ask'],
  [33, 'run', 'pnpm test', '214 tests réussis en 31 s'],
  [4, 'edit', 'CHANGELOG.md', ['', written['CHANGELOG.md'] as string]],
  [3, 'think', 'Tout est en place, je résume.'],
];
const RESULT = `Deux personnes ne peuvent plus réserver le même vélo. La vérification et l’écriture se faisaient l’une après l’autre, avec assez de temps entre les deux pour qu’une seconde demande passe. Elles se font maintenant dans une seule transaction.

\`\`\`ts src/reservations/creer.ts
${AFTER}
\`\`\`

La base refuse aussi, d’elle-même, deux créneaux qui se chevauchent pour un même vélo. Les réservations déjà faites ne changent pas.`;

const shot = picture(1280, 840);
const file = 'station-de-la-gare';
mkdirSync(join(HOME, 'data', 'files', file), { recursive: true });
writeFileSync(join(HOME, 'data', 'files', file, 'station.png'), shot);
const outline = { bytes: shot.length, width: 1280, height: 840 };
db.query('INSERT INTO files (id, name, outline) VALUES (?, ?, ?)').run(file, 'station.png', JSON.stringify(outline));
const station = { type: 'artifact', id: file, mimeType: 'image/png', name: 'station.png', ...outline };

const lead: Turn = { ago: 1130, asks: 'Passe les paiements sur la nouvelle API, sans couper les locations en cours.', steps: work('chef', 1120), answer: 'La cartographie est faite : onze appels, tous dans `src/paiement`. J’ai donné une partie à chaque agent.', status: 'running' };

db.transaction(() => {
  const long: Turn[] = Array.from({ length: 480 }, (_, index) => ({ ago: 900_000 - index * 60, asks: `Et la station ${index + 1} ?`, steps: [], answer: `La station ${index + 1} a **${(index * 7) % 20} vélos** libres.\n\n- ${index % 5} en réparation\n- ${index % 3} électriques` }));
  conversation('Relevé des mille messages', long);
  conversation('Traduire les courriels en allemand', [{ ago: 9000, asks: 'Traduis tous les courriels en allemand, en vouvoyant.', steps: work('allemand', 640), status: 'error', error: 'La connexion s’est coupée trois fois de suite.' }]);
  conversation('Passer les tests à Vitest', [{ ago: 15_000, asks: 'Passe toute la suite de Jest à Vitest, sans changer ce que les tests vérifient.', steps: Array.from({ length: 36 }, (_, index) => work(`vitest${index}`, 210)).flat(), answer: 'La suite tourne sur Vitest, douze fichiers changés. Elle prend 31 secondes au lieu de deux minutes.\n\nIl reste `tests/carte` : six tests veulent un vrai écran, que Vitest n’a pas. Je propose de les passer dans les parcours complets, si cela vous va.' }]);

  const teams: [string, Turn, [name: string, after: number, seconds: number, state?: 'running' | 'error'][]][] = [
    ['Remplacer le moteur de recherche', { ago: 5200, asks: 'Remplace le moteur de recherche de la boutique et de la caisse. Aucun résultat trouvé aujourd’hui ne doit disparaître demain.', steps: work('recherche', 1930), answer: 'Les vingt parties sont faites. L’index complet tient en 90 Mo et répond en 12 millisecondes.' }, Array.from({ length: 20 }, (_, index) => [`Partie ${index + 1} du moteur de recherche`, 60 + index * 80, 280 + ((index * 97) % 330)])],
    ['Migrer les paiements', lead, [['Cartographier les appels', 40, 190], ['Écrire l’adaptateur', 240, 310], ['Textes des reçus', 240, 160], ['Migrer le panier', 560, 560, 'running'], ['Migrer les remboursements', 560, 210], ['Migrer les abonnements', 560, 180, 'error'], ['Relire la sécurité', 800, 320, 'running'], ['Tests de bout en bout', 900, 220, 'running']]],
  ];
  for (const [title, turn, children] of teams) {
    const parent = conversation(title, [turn]);
    for (const [name, after, seconds, status] of children) {
      const error = status === 'error' ? 'La clé de test a expiré.' : undefined;
      const task = `${name}. Garde les anciens reçus lisibles, et rends la liste de ce qui a changé.`;
      const steps = work(name, seconds);
      const child = conversation(name, [{ ago: turn.ago - after, asks: task, steps, ...(status === undefined ? { answer: 'C’est fait, les tests passent.' } : { status }), ...(error === undefined ? {} : { error }) }], { parentThreadId: parent });
      document(`child/${child}`, { task, profile_id: 'conversation' });
    }
  }

  conversation('Cartes hors ligne des stations isolées', [{ ago: 65, asks: 'Garde la carte des stations isolées quand il n’y a pas de réseau.', steps: [...looks, ...work('cartes', 40), [8, 'edit', 'src/carte/cache.ts', 24]], status: 'running' }]);
  const prompt = 'Deux personnes peuvent réserver le même vélo si elles cliquent en même temps : on l’a vu samedi à la gare, avec le vélo 12. Trouve pourquoi et corrige, avec un test qui échoue avant.\nNe touche pas aux réservations déjà faites, et ouvre une pull request à la fin.';
  const fixed = conversation('Empêcher les doubles réservations', [
    { ago: 700, asks: 'Où est-ce qu’on vérifie qu’un vélo est libre ?', steps: looks, answer: [{ type: 'text', text: 'Dans `src/reservations/creer.ts`, juste avant d’écrire la réservation.\n\n| Étape | Fichier |\n|---|---|\n| Vérifier | `disponible.ts` |\n| Écrire | `creer.ts` |' }] },
    { ago: 500, asks: prompt, steps: corrects, answer: [{ type: 'text', text: RESULT }, station] },
  ]);
  const message = db.query("SELECT message, idx FROM parts JOIN messages ON messages.seq = message WHERE thread = ? AND head ->> 'type' = 'artifact'").get(fixed) as { message: number; idx: number };
  db.query('INSERT INTO holds (file, message, idx) VALUES (?, ?, ?)').run(file, message.message, message.idx);
  // Read a day from now, so that nobody asks GitHub about it.
  const link = { url: 'https://github.com/cyclade/cyclade/pull/318', repository: 'cyclade/cyclade', number: 318, title: 'Un seul client par vélo et par créneau', state: 'OPEN', draft: false, head: 'reservations/creneau-unique', base: 'main', headRepository: 'cyclade/cyclade', checkedAt: now + 86_400_000 };
  document(`pulls/${fixed}`, { links: [link] });
})();
db.close();

const { host, port, token } = JSON.parse(readFileSync(join(HOME, 'data', 'core.json'), 'utf8')) as Record<string, string>;
if (values.ui !== '') console.log(`http://${host}:${port}/?token=${token}`);
console.log(`BOITE_DATA_DIR=${join(HOME, 'data')} target/debug/boite-app`);
for (const signal of ['SIGINT', 'SIGTERM'] as const) process.on(signal, () => core.kill('SIGTERM'));
await core.exited;
