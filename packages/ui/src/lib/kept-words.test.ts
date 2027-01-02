import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, expect, test } from 'vitest';
import { saidText } from './errors';
import { pickLocaleSetting } from './i18n.svelte';
import { KEPT_REFUSALS, keptText } from './kept-words';
import { strings as en } from './strings/en/kept';
import { strings as refusals } from './strings/en/said';

afterEach(() => pickLocaleSetting('en'));

test('every sentence known by its words is one the core still writes', () => {
  const crates = join(import.meta.dirname, '../../../../crates');
  const plain = (text: string) => text.replace(/\\\n\s*/g, '').replace(/\\"/g, '"').replace(/\{[\w:.#?]*\}/g, '{}');
  const sources = ['core', 'agents', 'host', 'browser'].flatMap(crate => readdirSync(join(crates, crate, 'src'), { recursive: true, encoding: 'utf8' })
    .filter(file => file.endsWith('.rs')).map(file => plain(readFileSync(join(crates, crate, 'src', file), 'utf8')))).join('\n');
  /** The core puts these together from pieces that differ, so each is found by the last of them. */
  const joined: Record<string, string> = {
    exitedSaying: 'exited with code {}', exited: 'exited with code {}', killedSaying: 'was ended by signal {}', killed: 'was ended by signal {}',
    fullOne: 'likely in every request: {}. Shrink {}, then write to the thread.', fullMany: 'likely in every request: {}. Shrink {}, then write to the thread.',
    providerOff: 'turn it on in Settings > Providers, or', providerBlocked: "is blocked by your organization's policy;",
    pluginMissing: '{} is missing. {} {}.', pluginAgain: '{}; starting it again{}.', pluginAgainIn: '{}; starting it again{}.',
    olderStayed: '{} older messages stayed on the machine this {} came from.', olderStayedMochi: '{} older messages stayed on the machine this {} came from.',
    moveFailedAgent: 'The move to project {} {} asked for did not happen: {}', moveFailedUser: 'The move to project {} {} asked for did not happen: {}',
    skippedWake: "Skipped {}: today's turns cost ${}, past the daily budget of ${}. Wakes resume tomorrow; your messages still run.",
    skippedTrigger: "Skipped {}: today's turns cost ${}, past the daily budget of ${}. Wakes resume tomorrow; your messages still run.",
    skippedRoutine: "Skipped {}: today's turns cost ${}, past the daily budget of ${}. Wakes resume tomorrow; your messages still run.",
    heldPaused: 'It runs once {} resumes.', heldAllPaused: 'It runs once mochis resume.', heldArchived: 'It will not run.',
    heldOff: 'It runs once {} is turned on in Settings > Providers, or {} moves to another model.', heldSpent: 'It runs tomorrow, or once the budget is raised.',
    signInAlone: '{} but the account is not connected. Retry the connection.', codexAlone: '{} but the account is not connected. Retry the connection.',
    councilStopped: 'Stopped by {}.', councilStoppedAgent: 'Stopped by {}.',
    runsThere: 'is still running there: wait for it to finish',
    mcpDeclined: 'The sign-in did not complete{}', mcpNeedsSecret: 'needs a client secret', mcpTakesNoSecret: 'takes no client secret Boite can send',
    gitFailed: 'git {} failed{}: {}', noRunSaying: 'could not run', noRun: 'could not run',
    museSignedOut: 'Muse Code is not signed in: sign this account in from Providers',
    installFull: 'the disk is full at {} of {}; make some room, then install again to resume',
    installTries: '{} at {} of {}, and {} retries did not get past it; install again to resume',
    installRoom: 'not enough free space for {}: {} needed, {} free',
    installUsedOne: '{} is running {} {} right now', installUsed: '{} is running {} {} right now',
    updateFolder: 'or replace the program by hand with {} from the npm package {}@{}.',
    updateStuckWhy: '{} ran its updater and still reports {}{}', updateStuck: '{} ran its updater and still reports {}{}',
    updateBackSays: '{}; Boite put back {}{}; {}', updateBack: '{}; Boite put back {}{}; {}',
    browserNone: 'was found on this machine; install one or set {} to its executable',
    callSignalWhy: '`{}` exited with {}{}', callSignal: '`{}` exited with {}{}', callExitWhy: '`{}` exited with {}{}', callExit: '`{}` exited with {}{}',
  };
  for (const code of KEPT_REFUSALS) expect(sources, code).toContain(plain(refusals.said[code]));
  for (const [code, sentence] of Object.entries(en.kept)) expect(sources, code).toContain(joined[code] ?? plain(sentence));
});

test('a kept sentence is said in the language of the reader, with what stands in it', async () => {
  const signedOut = 'Claude is signed out. Sign in again, then resume this conversation.';
  expect(keptText(signedOut)).toBe(signedOut);
  await pickLocaleSetting('fr');
  expect(keptText(signedOut)).toBe('Claude est déconnecté. Reconnectez-vous, puis reprenez cette conversation.');
  expect(keptText('/home/me/a.toml is missing. Reinstall boite-a.')).toBe("/home/me/a.toml n'est plus là. Réinstallez boite-a.");
  expect(keptText('Held the next turn of its goal: Momo is paused. It runs once Momo resumes.')).toBe('En attente, le prochain tour de son objectif : Momo est en pause. Cela part dès que Momo reprend.');
  expect(keptText("Skipped a wake: today's turns cost $3.20, past the daily budget of $3.00. Wakes resume tomorrow; your messages still run.")).toContain('ont coûté 3.20 $, au-delà du budget de 3.00 $');
  expect(keptText('Could not start the sign-in to Notes: The sign-in page came back without a code')).toBe("La connexion à Notes n'a pas pu commencer : La page de connexion est revenue sans code");
  expect(keptText('`npm install -g pi@2` left Pi unable to start (`pi --version` exited with 1: no such file); Boite put back 1.9; Boite skips 2.0 until a newer release'))
    .toBe("après `npm install -g pi@2`, Pi ne démarre plus (`pi --version` s'est arrêté avec le code 1 : no such file) ; Boite a remis 1.9 ; Boite passe 2.0 jusqu'à une version plus récente");
  expect(keptText('Claude is overloaded and refused the request. API Error: 529. Try later.')).toBe('Claude est surchargé et a refusé la demande. API Error: 529. Try later.');
  expect(saidText('Paused after 8 turns without a completion claim. Resume to continue.')).toBe("En pause après 8 tours sans que l'agent dise avoir fini. Reprenez pour continuer.");
});

test('why a download failed is said whole in the language of the reader', async () => {
  await pickLocaleSetting('fr');
  expect(keptText('bots could not be downloaded: its server did not answer. Check the connection of this machine, then try again.'))
    .toBe("bots n'a pas pu être téléchargé : son serveur n'a pas répondu. Vérifiez la connexion de cette machine, puis réessayez.");
  expect(keptText('bots download returned HTTP 503.')).toBe('Le téléchargement de bots a répondu HTTP 503.');
  expect(keptText('the connection dropped at 0 MB of 12 MB of sherpa, and 5 retries did not get past it; install again to resume'))
    .toBe("la connexion s'est coupée après 0 Mo sur 12 Mo de sherpa, malgré 5 nouveaux essais ; relancez pour reprendre");
});

test('what an agent says for itself stays as it said it', async () => {
  await pickLocaleSetting('fr');
  for (const own of ['', 'There is no active session.', 'The model is overloaded.\nTry again.']) expect(keptText(own)).toBe(own);
});

// Looked for with a regular expression, three names in one sentence tried each word with each other: 2.6 s for 10,000 characters.
test('a long text of another program is read through once', async () => {
  await pickLocaleSetting('fr');
  const trace = Array.from({ length: 4000 }, (_, line) => `at step ${line} of run (${line}.js), and more is on its way, with 3 retries`).join('\n');
  expect(keptText(trace)).toBe(trace);
  expect(keptText(`the pi agent exited with code 1: ${trace}`)).toBe(`L'agent pi s'est arrêté avec le code 1 : ${trace}`);
});
