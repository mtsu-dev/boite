/** The agent of `agent-update-pause.test.ts` on Windows, packed by `programOf`: `echo` is the echo agent, the rest is for Bun. */
const args = process.argv.slice(2);
const child = Bun.spawn(args[0] === 'echo' ? ['boite', 'echo'] : ['bun', ...args], { stdio: ['inherit', 'inherit', 'inherit'], windowsHide: true });
process.exit(await child.exited);

export {};
