import { expect, test } from 'bun:test';
import { diskLines, stackLines } from './stall-trace.ts';

test('a stall trace keeps the call stacks and nothing else the debugger prints', () => {
  const output = [
    'CommandLine: "D:\\a\\_temp\\setup.exe" /S',
    'Symbol search path is: srv*D:\\a\\_temp\\symbols',
    '    TAURI_SIGNING_PRIVATE_KEY=secret',
    '0:000> ~*k 60;q',
    '.  0  Id: 1a10.1f30 Suspend: 1 Teb: 0287d000 Unfrozen',
    'ChildEBP RetAddr      ',
    '02a3f2c0 77482839     ntdll!NtDelayExecution+0xc',
    '02a3f34c 75340c6f     shell32!CShellLink::_SaveToFile(void)+0x50',
    '(Inline) --------     combase!CoCreateInstance+0x2b',
    'WARNING: Stack unwind information not available. Following frames may be wrong.',
    '02a3fd24 000333a0     setup+0x33a0',
    '02a3fd28 000333a4     <Unloaded_System.dll>+0x1a2b',
    '02a3fddc 00000000     0x33a0',
    '02a3fde0 73656372 65740000 00000000  secret..........',
    '   1  Id: 1a10.1f94 Suspend: 1 Teb: 02881000 Unfrozen',
    'quit:',
  ].join('\r\n');
  expect(stackLines(output)).toEqual([
    'thread 0', '  ntdll!NtDelayExecution+0xc', '  shell32!CShellLink::_SaveToFile(void)+0x50', '  combase!CoCreateInstance+0x2b',
    '  (the next frames may be wrong)', '  setup+0x33a0', '  <Unloaded_System.dll>+0x1a2b', '  0x33a0', 'thread 1',
  ]);
});

test('a stall trace names the busy disks and programs', () => {
  const csv = [
    '',
    '"(PDH-CSV 4.0)","\\\\HOST\\LogicalDisk(C:)\\Disk Read Bytes/sec","\\\\HOST\\LogicalDisk(C:)\\% Idle Time","\\\\HOST\\LogicalDisk(_Total)\\% Idle Time","\\\\HOST\\Process(svchost#3)\\IO Data Bytes/sec","\\\\HOST\\Process(bun)\\IO Data Bytes/sec"',
    '"12/24/2026 20:14:10.000","1000.4","2.0","50.0","900.0"," "',
    '"12/24/2026 20:14:11.000","3000.0","4.0","50.0","1100.0","0.0"',
    'The command completed successfully.',
  ].join('\r\n');
  expect(diskLines(csv)).toEqual(['disk C: Disk Read Bytes/sec 2000, % Idle Time 3', 'busiest programs, bytes/s: svchost#3 1000']);
});
