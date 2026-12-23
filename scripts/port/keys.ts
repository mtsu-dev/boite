/**
 * Tells what one core says and another never does, over all that the same tests made both say:
 *
 *     bun scripts/port/tests.ts --core ts --wire theirs
 *     bun scripts/port/tests.ts --core target/debug/boite --wire ours
 *     bun scripts/port/keys.ts theirs ours [part of a name]...
 *
 * `wire.ts` has the compiler find what the contract does not allow. This one finds what the contract lets a core leave
 * out: the optional field that never comes, the state it never tells, the refusal without its code or data.
 *
 * - `-` a field, or a kind of record, that only the first core has
 * - `~` what a field is or says with the first core only: a type, or a word where there are few of them
 * - `+` a field that only the second has
 */
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

/** A field with more words than this holds names and texts, not states. */
const FEW = 12;

/** What each field was, by the thing said and the field. `#` holds how often it was said. */
type Said = Map<string, Map<string, Set<string>>>;

const { positionals: [theirs, ours, ...patterns] } = parseArgs({ allowPositionals: true });
if (theirs === undefined || ours === undefined) throw new Error('give the folders of two cores');

function read(folder: string): Said {
  const said: Said = new Map();
  for (const file of readdirSync(folder)) {
    for (const line of readFileSync(join(folder, file), 'utf8').split('\n').filter(Boolean)) {
      const [kind, name, field = '', what = ''] = line.split('\t');
      const of = `${kind} ${name}`;
      if (!said.has(of)) said.set(of, new Map());
      const fields = said.get(of) as Map<string, Set<string>>;
      if (!fields.has(field)) fields.set(field, new Set());
      fields.get(field)?.add(what);
    }
  }
  return said;
}

/** Where a field stands: nothing is told of the fields of a record that never came. */
const above = (field: string): string => field.replace(/<[\w-]+>$/, '').replace(/(\[\]|\.[^.[\]<>]*)$/, '');
const often = (fields: Map<string, Set<string>>): number => Math.max(...[...(fields.get('#') ?? ['0'])].map(Number));
const words = (what: Set<string>): string[] => [...what].filter((one) => one.startsWith('"'));

const [first, second] = [read(theirs), read(ours)];
let [never, less] = [0, 0];
for (const [of, fields] of [...first].sort(([a], [b]) => a.localeCompare(b))) {
  if (patterns.length > 0 && !patterns.some((pattern) => of.includes(pattern))) continue;
  const mine = second.get(of);
  if (mine === undefined) {
    never += 1;
    console.log(`${of}: never, where the other has ${often(fields)}`);
    continue;
  }
  const lines: string[] = [];
  for (const [field, what] of [...fields].sort(([a], [b]) => a.localeCompare(b))) {
    const here = mine.get(field);
    if (field === '#') continue;
    if (here === undefined) {
      if (field === '' || mine.has(above(field)) || above(field) === '') lines.push(`  - ${field}  ${[...what].slice(0, 4).join(' ')}`);
      continue;
    }
    const few = words(what).length <= FEW;
    const lost = [...what].filter((one) => !here.has(one) && (few || !one.startsWith('"')));
    if (lost.length > 0) lines.push(`  ~ ${field}  ${lost.join(' ')}`);
  }
  for (const field of mine.keys()) if (!fields.has(field) && fields.has(above(field))) lines.push(`  + ${field}`);
  if (lines.length === 0) continue;
  less += 1;
  console.log(`${of}: said ${often(fields)} times there, ${often(mine)} here\n${lines.join('\n')}`);
}
console.log(`${first.size} things said by the first core: ${never} never by the second, ${less} with a difference`);
