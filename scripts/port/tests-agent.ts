/**
 * The test agent of a core whose test may put a driver in its place: the core starts it as `boite echo`, and it says
 * what the test has it say (`tests-driver.ts`), or else hands over to the real one.
 *
 *     bun tests-agent.ts <socket of the test> <program of the core>
 */
import { connect } from 'node:net';

const [socket, program] = process.argv.slice(2) as [string, string];
const link = connect(socket);
link.on('error', () => process.exit(1));
link.on('close', () => process.exit(0));
const { BOITE_THREAD_ID: thread, BOITE_ECHO_BARE: bare, BOITE_ECHO_TOLD: told } = process.env;
link.write(`${JSON.stringify({ thread, isBare: bare !== undefined, told })}\n`);
link.once('data', (first) => {
  if (first.toString() === 'real\n') {
    link.removeAllListeners('close');
    link.destroy();
    const agent = Bun.spawn([program, 'echo'], { stdin: 'inherit', stdout: 'inherit', stderr: 'inherit' });
    process.on('SIGTERM', () => agent.kill());
    void agent.exited.then((code) => process.exit(code));
    return;
  }
  process.stdin.pipe(link);
  link.pipe(process.stdout);
});
