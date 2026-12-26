/**
 * A mobile network between a page and a core of this machine, made by the Linux kernel. Both ends speak its own TCP
 * across it, so a handshake, a slow start, a lost packet and a full queue cost what they cost outside. `wire.ts` is a
 * relay: it counts bytes, and hides all four.
 *
 * It takes `sudo` without a password and the module `sch_netem`, on a machine that measures nothing else: a virtual
 * machine that is thrown away.
 */
import assert from 'node:assert/strict';

/** Both ways together in milliseconds, the rate each way (0 for no limit), and how many packets in a hundred are lost and sent again. */
export interface Road { rtt: number; mbit: number; late: number }

/** Where a page finds the core across the road. The loopback stays as fast as it is. */
export const ACROSS = '192.168.77.2';
const DEVICE = 'road0';
/** What a cell keeps for a phone that reads slowly: about a second at 1 Mbit/s. */
const QUEUE = 100;

function run(...command: string[]): string {
  const { success, stdout, stderr } = Bun.spawnSync(command);
  assert(success, `${command.join(' ')}: ${stderr.toString().trim()}`);
  return stdout.toString();
}
const root = (...command: string[]): string => run('sudo', '-n', ...command);

export class Link {
  #before = { up: 0, down: 0 };
  readonly #dead: string[][] = [];

  constructor(private readonly port: number) {
    this.close();
    root('modprobe', 'sch_netem');
    root('ip', 'link', 'add', DEVICE, 'type', 'dummy');
    root('ip', 'addr', 'add', `${ACROSS}/24`, 'dev', DEVICE);
    root('ip', 'link', 'set', DEVICE, 'up');
    // The loopback carries packets as large as the ones outside.
    root('ip', 'link', 'set', 'lo', 'mtu', '1500');
    root('ethtool', '-K', 'lo', 'tso', 'off', 'gso', 'off', 'gro', 'off');
    // What one connection learned about the road is no help to the next.
    root('sysctl', '-q', 'net.ipv4.tcp_no_metrics_save=1');
    root('tc', 'qdisc', 'add', 'dev', 'lo', 'root', 'handle', '1:', 'prio', 'bands', '5', 'priomap', ...Array.from({ length: 16 }, () => '0'));
    for (const [band, side] of [[4, 'dport'], [5, 'sport']] as const) {
      root('tc', 'qdisc', 'add', 'dev', 'lo', 'parent', `1:${band}`, 'handle', `${band}0:`, 'netem', 'limit', `${QUEUE}`);
      root('tc', 'filter', 'add', 'dev', 'lo', 'parent', '1:', 'protocol', 'ip', 'u32', 'match', 'ip', side, `${port}`, '0xffff', 'match', 'ip', 'dst', `${ACROSS}/32`, 'flowid', `1:${band}`);
    }
  }

  /** What the road is from now on. Null is a tunnel: nothing gets through. */
  shape(road: Road | null): void {
    const { rtt, mbit, late } = road ?? { rtt: 0, mbit: 0, late: 100 };
    for (const band of [4, 5]) {
      root('tc', 'qdisc', 'change', 'dev', 'lo', 'parent', `1:${band}`, 'handle', `${band}0:`, 'netem',
        'limit', `${mbit === 0 ? 10_000 : QUEUE}`, 'delay', `${rtt / 2}ms`, 'loss', `${late}%`, 'rate', mbit === 0 ? '10gbit' : `${mbit}mbit`);
    }
  }

  /** The phone took another network: what is open now is silent for good and nobody says so, what opens from now on is not. */
  move(): void {
    const open = run('ss', '-Htn', 'state', 'established', 'dst', ACROSS, 'and', 'dport', '=', `:${this.port}`);
    for (const [, phone] of open.matchAll(/:(\d+)\s+\S+:\d+\s*$/gm)) {
      for (const ways of [['--sport', phone!, '--dport', `${this.port}`], ['--sport', `${this.port}`, '--dport', phone!]]) {
        const rule = ['INPUT', '-i', 'lo', '-p', 'tcp', ...ways, '-j', 'DROP'];
        root('iptables', '-I', ...rule);
        this.#dead.push(rule);
      }
    }
    assert(this.#dead.length > 0, 'nothing was open');
  }

  /** Bytes since the last `reset`, with the headers of every packet: what a data plan counts. */
  read(): { up: number; down: number } {
    const all = JSON.parse(run('tc', '-s', '-j', 'qdisc', 'show', 'dev', 'lo')) as { handle: string; bytes: number }[];
    const of = (handle: string): number => all.find((one) => one.handle === handle)?.bytes ?? 0;
    return { up: of('40:') - this.#before.up, down: of('50:') - this.#before.down };
  }

  reset(): void {
    this.#before = { up: 0, down: 0 };
    this.#before = this.read();
  }

  close(): void {
    for (const rule of this.#dead.splice(0)) Bun.spawnSync(['sudo', '-n', 'iptables', '-D', ...rule]);
    Bun.spawnSync(['sudo', '-n', 'tc', 'qdisc', 'del', 'dev', 'lo', 'root']);
    Bun.spawnSync(['sudo', '-n', 'ip', 'link', 'del', DEVICE]);
  }
}
