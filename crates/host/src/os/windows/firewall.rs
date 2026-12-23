//! Whether the firewall lets other machines reach a program, and the one rule that has it do so.
//!
//! Windows asks the person the first time a program listens, and blocks it until they answer, and for good when they
//! dismiss that. A block wins over a permission, so the rule goes in as the only one the program has. Reading takes no
//! rights; changing does, and Windows asks for them itself.

use base64::{Engine as _, prelude::BASE64_STANDARD};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// Prints the rules for what comes in, the networks and where the firewall is off, as JSON.
const LOOK: &str = r"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$program = {program}
$fw = New-Object -ComObject HNetCfg.FwPolicy2
$rules = @($fw.Rules | Where-Object { $_.Direction -eq 1 -and $_.Enabled -and $_.ApplicationName -and [Environment]::ExpandEnvironmentVariables($_.ApplicationName) -ieq $program } | ForEach-Object { @{ action = [int]$_.Action; profiles = [int]$_.Profiles } })
$networks = @(Get-NetConnectionProfile | ForEach-Object { @{ adapter = [string]$_.InterfaceAlias; category = [string]$_.NetworkCategory } })
$off = 0
foreach ($bit in 1, 2, 4) { if (-not $fw.FirewallEnabled($bit)) { $off = $off -bor $bit } }
[Console]::Out.Write((ConvertTo-Json -InputObject @{ rules = $rules; networks = $networks; off = $off } -Compress -Depth 4))
";

/// On private networks alone: a café or a station stays closed.
const ALLOW: &str = r"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$program = {program}
Get-NetFirewallApplicationFilter | Where-Object { $_.Program -and [Environment]::ExpandEnvironmentVariables($_.Program) -ieq $program } | Get-NetFirewallRule | Where-Object { $_.Direction -eq 'Inbound' } | Remove-NetFirewallRule
New-NetFirewallRule -DisplayName 'Boite' -Description 'Lets a phone or another computer on a private network reach Boite.' -Direction Inbound -Action Allow -Program $program -Protocol TCP -Profile Private | Out-Null
";

/// Runs another script with the rights of an administrator. Who refuses them ends it with [`REFUSED`]: Windows says so
/// by a number, and in words of the person's language.
const ELEVATE: &str = r"
try {
  $info = New-Object System.Diagnostics.ProcessStartInfo
  $info.FileName = {shell}
  $info.Arguments = '{arguments}'
  $info.Verb = 'runas'
  $info.UseShellExecute = $true
  $info.WindowStyle = [System.Diagnostics.ProcessWindowStyle]::Hidden
  $run = [System.Diagnostics.Process]::Start($info)
  $run.WaitForExit()
  exit $run.ExitCode
} catch [System.ComponentModel.Win32Exception] {
  if ($_.Exception.NativeErrorCode -eq 1223) { exit 77 }
  exit 1
} catch {
  exit 1
}
";

pub struct Firewall {
    pub look: Command,
    pub allow: Command,
}

impl Firewall {
    /// Whether a program that listens has to be let through one.
    pub const IS_THERE: bool = true;
    /// What `allow` ends with when the person refuses.
    pub const REFUSED: i32 = 77;

    /// `None` on a system whose firewall is not looked at.
    pub fn of(program: &Path) -> Option<Self> {
        let program = quoted(program);
        let arguments = arguments(&ALLOW.replace("{program}", &program)).join(" ");
        let elevate = ELEVATE.replace("{shell}", &quoted(&shell())).replace("{arguments}", &arguments);
        Some(Self { look: script(&LOOK.replace("{program}", &program)), allow: script(&elevate) })
    }
}

fn shell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

/// Encoded, so that nothing in a path is read as something else.
fn arguments(script: &str) -> Vec<String> {
    let bytes: Vec<_> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let words = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand"];
    words.into_iter().map(String::from).chain([BASE64_STANDARD.encode(bytes)]).collect()
}

fn script(script: &str) -> Command {
    let mut command = Command::new(shell());
    command.args(arguments(script));
    command
}

/// Whether an adapter is on the network that this machine is on, by its name alone. `is_made` knows the others.
pub fn adapters(is_made: fn(&str) -> bool) -> Box<dyn Fn(&str) -> bool> {
    Box::new(move |name| !is_made(name))
}
