/*
 * Who signed an executable, the check Codex Computer Use runs before the core
 * starts or loads anything of the ChatGPT app (desktop/codex-computer-use/).
 * macOS asks `codesign` for a strict verification and the Team ID; Windows
 * asks Windows PowerShell for the Authenticode status and the signer's
 * subject. The commands run through the caller's `run`, which goes through
 * the process registry, so this file starts no process itself.
 *
 * The checks follow codex-computer-use-mcp
 * (https://github.com/jellyfish-p/codex-computer-use-mcp, `src/direct-broker.ts`
 * `verifySignedBinary` and `src/windows-sky-broker.ts` `verifyAuthenticodeBinary`),
 * MIT License, Copyright (c) 2026 Thomas Mustier; see THIRD_PARTY_NOTICES.md.
 */
import { join } from 'node:path';
import type { CodeSignatureCheck, SignatureRun } from './types.ts';

/** macOS: valid under `codesign --verify --strict`, and signed by the team `teamId`. */
export async function macosCodeSignature(path: string, teamId: string, run: SignatureRun): Promise<CodeSignatureCheck> {
  const verify = await run('/usr/bin/codesign', ['--verify', '--strict', path]);
  if (verify.code !== 0) return { valid: false, reason: `${path} has no valid signature (codesign --verify exited with ${verify.code ?? 'no code'})` };
  const details = await run('/usr/bin/codesign', ['-dv', '--verbose=2', path]);
  // codesign writes its details on stderr.
  const team = /(?:^|\n)TeamIdentifier=([^\n]*)/.exec(`${details.stdout}\n${details.stderr}`)?.[1]?.trim() ?? null;
  if (details.code !== 0 || team !== teamId) return { valid: false, reason: `${path} is signed by team ${team ?? 'unknown'}, expected ${teamId}` };
  return { valid: true, signer: team };
}

/** The Windows PowerShell that ships with the system, never one found on PATH. */
export function windowsPowerShell(systemRoot = process.env['SystemRoot'] ?? 'C:\\Windows'): string {
  return join(systemRoot, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
}

/** The PowerShell script that prints `<status>|<signer subject>` for `path`. */
export function authenticodeScript(path: string): string {
  const literal = path.replaceAll("'", "''");
  // A parent PowerShell 7 can put incompatible modules first in PSModulePath: load Windows PowerShell's own.
  return `$ErrorActionPreference = 'Stop'; Import-Module "$PSHOME/Modules/Microsoft.PowerShell.Security/Microsoft.PowerShell.Security.psd1"; $signature = Get-AuthenticodeSignature -LiteralPath '${literal}'; [Console]::Out.Write($signature.Status.ToString() + '|' + [string]$signature.SignerCertificate.Subject)`;
}

/** Windows: Authenticode `Valid`, and a signer certificate whose organization is `organization`. */
export async function windowsCodeSignature(path: string, organization: string, run: SignatureRun, systemRoot?: string): Promise<CodeSignatureCheck> {
  const result = await run(windowsPowerShell(systemRoot), ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', authenticodeScript(path)]);
  const output = result.stdout.trim();
  const separator = output.indexOf('|');
  const status = separator < 0 ? output : output.slice(0, separator);
  if (result.code !== 0 || separator < 0 || status !== 'Valid') return { valid: false, reason: `${path} has no valid Authenticode signature (${status || `exit code ${result.code ?? 'none'}`})` };
  const subject = output.slice(separator + 1);
  const escaped = organization.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  if (!new RegExp(`(?:^|, )O="?${escaped}"?(?:,|$)`).test(subject)) return { valid: false, reason: `${path} is signed by ${subject || 'nobody named'}, expected ${organization}` };
  return { valid: true, signer: organization };
}
