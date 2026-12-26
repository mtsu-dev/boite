import { readFileSync, readdirSync, readlinkSync } from 'node:fs';

/** What one process has cost since it began, and what it holds now. */
export interface Cost {
  /** By thread: a thread that ends takes its count along. */
  wakes: Map<number, number>;
  cpuMs: number;
  /** Bytes it gave the system to write. On Windows, pipes and sockets count too. */
  wrote: number;
  /** Memory that is its own, and all it has mapped, in bytes. */
  own: number;
  mapped: number;
  /** Open files on Linux, handles on Windows. */
  open: number;
}

export interface Known { pid: number; parent: number; command: string }

const WINDOWS = process.platform === 'win32';

async function powershell<T>(script: string): Promise<T[]> {
  const run = Bun.spawn(['powershell', '-NoProfile', '-NonInteractive', '-Command', `${script} | ConvertTo-Json -Compress -Depth 2`], { windowsHide: true, stdout: 'pipe', stderr: 'pipe' });
  const said = await new Response(run.stdout).text();
  if (await run.exited !== 0) throw new Error(await new Response(run.stderr).text());
  const all = JSON.parse(said || '[]') as T | T[];
  return Array.isArray(all) ? all : [all];
}

export async function processes(): Promise<Known[]> {
  if (WINDOWS) {
    const all = await powershell<{ ProcessId: number; ParentProcessId: number; CommandLine: string | null }>('Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,CommandLine');
    return all.map((one) => ({ pid: one.ProcessId, parent: one.ParentProcessId, command: one.CommandLine ?? '' }));
  }
  return readdirSync('/proc').filter((name) => /^\d+$/.test(name)).flatMap((name) => {
    try {
      const stat = readFileSync(`/proc/${name}/stat`, 'utf8');
      const parent = Number(stat.slice(stat.lastIndexOf(')') + 2).split(' ')[1]);
      return [{ pid: Number(name), parent, command: readFileSync(`/proc/${name}/cmdline`, 'utf8').replaceAll('\0', ' ').trim() }];
    } catch { return []; }
  });
}

function onLinux(pid: number): Cost {
  const read = (name: string): string => { try { return readFileSync(`/proc/${pid}/${name}`, 'utf8'); } catch { return ''; } };
  const number = (text: string, name: string): number => Number(new RegExp(`^${name}:\\s+(\\d+)`, 'm').exec(text)?.[1] ?? 0);
  const wakes = new Map<number, number>();
  let cpu = 0;
  for (const task of readdirSync(`/proc/${pid}/task`)) {
    wakes.set(Number(task), number(read(`task/${task}/status`), 'voluntary_ctxt_switches'));
    cpu += Number(read(`task/${task}/schedstat`).split(' ')[0] ?? 0);
  }
  const [memory, io] = [read('smaps_rollup'), read('io')];
  return {
    wakes, cpuMs: cpu / 1e6, wrote: number(io, 'write_bytes'),
    own: number(memory, 'Anonymous') * 1024, mapped: number(memory, 'Rss') * 1024,
    open: readdirSync(`/proc/${pid}/fd`).length,
  };
}

/** What each of these costs, all read at one moment. One that is gone is left out. */
export async function costs(pids: number[]): Promise<Map<number, Cost>> {
  const all = new Map<number, Cost>();
  if (pids.length === 0) return all;
  if (!WINDOWS) {
    for (const pid of pids) { try { all.set(pid, onLinux(pid)); } catch { /* It ended. */ } }
    return all;
  }
  const which = pids.map((pid) => `IDProcess=${pid}`).join(' OR ');
  const [processes, threads] = await Promise.all([
    powershell<Record<string, string | number>>(`Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter '${which}' | Select-Object IDProcess,PercentProcessorTime,HandleCount,WorkingSet,WorkingSetPrivate,IOWriteBytesPersec`),
    powershell<Record<string, number>>(`Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter '${which}' | Select-Object IDProcess,IDThread,ContextSwitchesPersec`),
  ]);
  for (const one of processes) {
    all.set(Number(one.IDProcess), {
      wakes: new Map(threads.filter((thread) => thread.IDProcess === one.IDProcess).map((thread) => [thread.IDThread!, thread.ContextSwitchesPersec!])),
      cpuMs: Number(one.PercentProcessorTime) / 1e4, wrote: Number(one.IOWriteBytesPersec),
      own: Number(one.WorkingSetPrivate), mapped: Number(one.WorkingSet), open: Number(one.HandleCount),
    });
  }
  return all;
}

/** How often its threads woke between the two. */
export function woke(before: Cost, after: Cost): number {
  let count = 0;
  for (const [thread, wakes] of after.wakes) count += wakes - (before.wakes.get(thread) ?? 0);
  return count;
}

/** The files a process has open below a folder, on Linux. */
export function filesBelow(pid: number, folder: string): string[] {
  if (WINDOWS) return [];
  return readdirSync(`/proc/${pid}/fd`).flatMap((name) => {
    try { const at = readlinkSync(`/proc/${pid}/fd/${name}`); return at.startsWith(folder) ? [at] : []; } catch { return []; }
  });
}
