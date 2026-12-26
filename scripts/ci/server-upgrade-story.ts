/** What a person sees of a server that comes to another version. */
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { ThreadId } from '../../packages/contracts/src/index.ts';
import { Life } from './desktop-upgrade-life.ts';
import { More, said, type Said, type Server } from './server-upgrade-owner.ts';

/** Two conversations whose agents work until `opens`. */
export interface Work { alone: ThreadId; followed: ThreadId; opens: () => void; began: () => number }

/** One account of a machine, and what was seen there. */
export class Story {
  failed = 0;
  step = '';
  life!: Life;
  more!: More;

  constructor(readonly server: Server) {}

  say(mark: string, what: string, detail: string): void {
    console.log(`${mark.padEnd(6)} ${this.step} | ${what}: ${detail.replaceAll('\n', '\n         ')}`);
  }
  note = (what: string, { code, text }: Said): void => this.say(code === 0 ? 'said' : `said${code}`, what, text);
  check = async (what: string, work: () => Promise<string>): Promise<void> => {
    await work().then(detail => this.say('ok', what, detail), (error: Error) => { this.failed += 1; this.say('FAILS', what, error.message); });
  };

  /** Everything that is done there before its first update. The folder is one that the server reaches by the same name. */
  async lives(directory: string, seconds?: number): Promise<void> {
    const since = performance.now(), { core, version } = await this.server.arrives(undefined, seconds);
    this.say('ok', 'it is installed', `${version} answers after ${Math.round(performance.now() - since)} ms`);
    this.life = await Life.begin(directory, core);
    this.more = await More.begin(this.server, this.life);
  }

  /** Two conversations at work, one with a prompt behind it, a terminal, and a question. `opens` ends the work. */
  async atWork(name: string): Promise<Work> {
    const door = join(this.life.directory, name);
    const alone = await this.life.busy(door, false), followed = await this.life.busy(door);
    await this.more.open();
    return { alone, followed, opens: () => writeFileSync(door, ''), began: () => this.life.began(door) };
  }

  /** The new version is there, however it came. */
  async comes(wanted: string | undefined, silence: () => string, words = this.life.words, seconds = 120): Promise<void> {
    const { core, version } = await this.server.arrives(wanted, seconds).catch(async (error: Error) => {
      this.note('boite server check', await this.server.cli('server', 'check'));
      this.note('all that ran', await said('journalctl', '--user', '--no-pager', '-n', '80', '-o', 'short-iso'));
      throw error;
    });
    this.say('ok', 'it runs', `${version}, ${silence()}`);
    await this.life.goesOn(this.check, core, words);
    await this.more.goesOn(this.check);
  }

  state = (): Promise<void> => this.server.state((what, seen) => typeof seen === 'string' ? this.say('seen', what, seen) : this.note(what, seen));

  /** It is stopped, with all that it ran. */
  rests = (): Promise<void> => this.check('what is left of it', async () => {
    const left = await this.server.processes();
    if (left.length > 0) throw new Error(left.join('\n'));
    return 'no process';
  });

  /** What was at work ended with its core, which `had` the time to say so or not, and the next one takes it up. */
  async cutIn(work: Work, had: 'time' | 'none' = 'time'): Promise<void> {
    work.opens();
    await this.check('the turn that was cut, and the prompt behind it', () => this.life.settles(work.followed));
    await this.check('a turn that was cut with nothing behind it', async () => {
      const turns = await this.life.takenUp(work.alone);
      if (had === 'time' && !turns.startsWith('a prompt stopped')) {
        const all = (await this.life.client.call('threads.get', { threadId: work.alone })).turns;
        throw new Error(`it reads as a failure: ${turns}, ${all.map(({ error }) => error ?? 'no word').join(', ')}`);
      }
      return turns;
    });
    await this.check('a question that waited', () => this.more.unasked());
    await this.check('a terminal', () => this.more.newTerminal());
  }

  /** The agents did not notice that the core is another one. */
  async livedOn(work: Work): Promise<void> {
    await this.check('the agents at work are the same', async () => {
      if (work.began() !== 2) throw new Error(`they began ${work.began()} times`);
      return `${await this.life.underWay(work.alone)} goes on`;
    });
    await this.check('the terminal is the same', () => this.more.sameTerminal());
    await this.check('a question that waited', () => this.more.answered());
    work.opens();
    await this.check('the turn ends, and the prompt behind it goes', () => this.life.settles(work.followed));
  }

  async tells(): Promise<boolean> {
    if (this.failed > 0) this.note('the log of the unit', await this.server.log());
    this.step = 'the end';
    this.say(this.failed === 0 ? 'ok' : 'FAILS', 'this way', `${this.failed} checks failed`);
    return this.failed === 0;
  }
}

/** Tells a story to its end, and whether it was a good one. */
export async function tell(story: Story, work: () => Promise<void>): Promise<boolean> {
  await work().catch((error: Error) => { story.failed += 1; story.say('FAILS', 'the check itself', error.stack ?? error.message); });
  return story.tells();
}
