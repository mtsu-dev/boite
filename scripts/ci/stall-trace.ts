import { writeFileSync } from 'node:fs';
import { join } from 'node:path';

/** The Windows SDK's 32-bit debugger, on the hosted images: an NSIS installer is a 32-bit program. */
const CDB = 'C:\\Program Files (x86)\\Windows Kits\\10\\Debuggers\\x86\\cdb.exe';
const SYSTEM_ROOT = process.env.SystemRoot ?? 'C:\\Windows';
const TYPEPERF = join(SYSTEM_ROOT, 'System32', 'typeperf.exe');
// The installer tests allow 30 s, 10 of them already spent waiting for the stalled run.
const STACK_MS = 10_000;
const DISK_MS = 4_000;

/**
 * Only thread numbers and call stacks. A debugger also prints command lines and
 * paths, and these logs are public.
 */
export function stackLines(output: string) {
  return output.split(/\r?\n/).flatMap((line) => {
    const thread = /^[.#\s]*(\d+)\s+Id: [0-9a-f]+\.[0-9a-f]+ /.exec(line);
    if (thread) return [`thread ${thread[1]}`];
    if (line.startsWith('WARNING: Stack unwind information not available.')) return ['  (the next frames may be wrong)'];
    const frame = /^(?:[0-9a-f]{8}|\(Inline\)) (?:[0-9a-f]{8}|-{8})\s+((?:[\w.]+|<Unloaded_[\w.]+>)(?:!.+|\+0x[0-9a-f]+)|0x[0-9a-f]+)$/.exec(line);
    return frame ? [`  ${frame[1]}`] : [];
  });
}

/** What typeperf's CSV says of each disk, and the five programs that read and wrote the most. */
export function diskLines(csv: string) {
  const rows = csv.split(/\r?\n/).filter((line) => line.startsWith('"')).map((line) => line.slice(1, -1).split('","'));
  const [header = [], ...samples] = rows;
  const disks = new Map<string, string[]>();
  const programs: [string, number][] = [];
  header.forEach((counter, column) => {
    const name = /\\(LogicalDisk|Process)\((.+)\)\\(.+)$/.exec(counter);
    const values = samples.map((row) => Number.parseFloat(row[column] ?? '')).filter(Number.isFinite);
    if (!name || !values.length || /^(_Total|Idle)$/.test(name[2]!)) return;
    const mean = values.reduce((sum, value) => sum + value, 0) / values.length;
    if (name[1] === 'Process') programs.push([name[2]!, mean]);
    else disks.set(name[2]!, [...disks.get(name[2]!) ?? [], `${name[3]} ${Math.round(mean)}`]);
  });
  const busiest = programs.filter(([, bytes]) => bytes > 0).sort((a, b) => b[1] - a[1]).slice(0, 5);
  return [
    ...[...disks].map(([disk, counters]) => `disk ${disk} ${counters.join(', ')}`),
    `busiest programs, bytes/s: ${busiest.map(([program, bytes]) => `${program} ${Math.round(bytes)}`).join(', ') || 'none'}`,
  ];
}

/** What a program printed within `ms`, even if it had to be stopped or would not die. */
async function read(command: string[], scratch: string, ms: number) {
  const at = Date.now();
  let text = '';
  try {
    const child = Bun.spawn(command, {
      env: { SystemRoot: SYSTEM_ROOT, TEMP: scratch, TMP: scratch },
      stdin: 'ignore', stdout: 'pipe', stderr: 'ignore', windowsHide: true, timeout: ms,
    });
    const drain = async () => {
      const decoder = new TextDecoder();
      for await (const chunk of child.stdout) text += decoder.decode(chunk, { stream: true });
      await child.exited;
    };
    await Promise.race([drain().catch(() => {}), Bun.sleep(ms + 500)]);
    return { text, end: `exit ${child.exitCode}, ${Date.now() - at} ms` };
  } catch { return { text, end: 'not started' }; }
}

/**
 * Prints where a stalled Windows process waits, then what the disks do. Never a memory dump.
 * Each part goes out as soon as it is read: the test's own time limit may cut the next one.
 */
export async function stallTrace(pid: number, scratch: string, print: (text: string) => void) {
  // First with local names only (-y, or cdb asks the symbol server by default): the
  // downloads can outlast STACK_MS.
  const script = join(scratch, 'stack.cdb');
  writeFileSync(script, ['~*k 60', `.sympath srv*${join(scratch, 'symbols')}*https://msdl.microsoft.com/download/symbols`,
    '.reload', '~*k 60', 'q', ''].join('\n'));
  // -pv holds the process still without debugging it, so the stack is the one of the stall.
  const stack = await read([CDB, '-pv', '-p', String(pid), '-y', scratch, '-cf', script], scratch, STACK_MS);
  print([`stacks, without then with symbols (cdb ${stack.end})`, ...stackLines(stack.text)].join('\n'));
  // Then the disks: cdb's own downloads would count, and the process it holds would look idle.
  const disk = await read([TYPEPERF, '-sc', '2', '\\LogicalDisk(*)\\Disk Read Bytes/sec', '\\LogicalDisk(*)\\Disk Write Bytes/sec',
    '\\LogicalDisk(*)\\% Idle Time', '\\LogicalDisk(*)\\Current Disk Queue Length', '\\Process(*)\\IO Data Bytes/sec'], scratch, DISK_MS);
  print([`disks, after the stacks (typeperf ${disk.end})`, ...diskLines(disk.text)].join('\n'));
}
