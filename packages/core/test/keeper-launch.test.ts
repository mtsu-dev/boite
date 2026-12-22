import { expect, test } from 'bun:test';
import { keeperUnitCommand, userServiceOf } from '../src/keeper/launch.ts';

test('a core in a user service gets its keeper a unit of its own, whichever process the service started', () => {
  // The desktop shell is the unit's main process and the core its child: stopping the unit ends both.
  expect(userServiceOf('0::/user.slice/user-1000.slice/user@1000.service/app.slice/boite-app.service\n')).toBe('boite-app.service');
  expect(userServiceOf('0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-boite@4f1c.service\n')).toBe('app-boite@4f1c.service');
  // A scope a desktop session made, a system service and no systemd at all keep the plain detached start.
  expect(userServiceOf('0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-boite-77.scope\n')).toBeNull();
  expect(userServiceOf('0::/system.slice/boite.service\n')).toBeNull();
  expect(userServiceOf('0::/user.slice/user-1000.slice/user@1000.service\n')).toBeNull();
  expect(userServiceOf('0::/\n')).toBeNull();
});

test('one process killed for memory does not stop the keeper unit, whatever the policy of the core unit', () => {
  const show = 'MemoryHigh=3221225472\nMemoryMax=4294967296\nCPUWeight=80\nOOMPolicy=stop\n';
  expect(keeperUnitCommand('/run/user/1000/boite/keeper-0123456789ab-v2.sock', show, ['/opt/boite/boite-core', '--keeper'])).toEqual([
    'systemd-run', '--user', '--unit=boite-keeper-0123456789ab-v2', '--collect', '--quiet',
    '--property=OOMPolicy=continue', '--property=MemoryHigh=3221225472', '--property=MemoryMax=4294967296', '--property=CPUWeight=80',
    '--setenv=PATH', '--setenv=HOME', '--setenv=LANG', '--', '/opt/boite/boite-core', '--keeper',
  ]);
});
