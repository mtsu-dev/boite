# Installs the Boite desktop app on Windows from a GitHub release of mtsu-dev/boite.
#
#   irm https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.ps1 | iex
#   iex "& { $(irm https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.ps1) } -Nightly -DryRun"
#
# -Nightly (or BOITE_CHANNEL=nightly) takes the newest nightly instead of the latest stable release;
# -Silent runs the installer without its pages (the NSIS /S flag);
# -DryRun downloads and checks the installer, then prints the steps without running it.
# BOITE_INSTALL_API_BASE, BOITE_INSTALL_DOWNLOAD_BASE and BOITE_INSTALL_ARCH exist for the tests only.
# Runs on Windows PowerShell 5.1 and PowerShell 7. Errors never call exit, which would close the window under iex.

param(
  [switch]$Nightly,
  [switch]$Silent,
  [switch]$DryRun
)

function Install-Boite {
  param([switch]$Nightly, [switch]$Silent, [switch]$DryRun)
  $ErrorActionPreference = 'Stop'
  # Windows PowerShell 5.1 draws a progress bar per received block, which makes a 70 MB download crawl.
  $ProgressPreference = 'SilentlyContinue'
  if ($PSVersionTable.PSVersion.Major -lt 6) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  }

  $apiBase = if ($env:BOITE_INSTALL_API_BASE) { $env:BOITE_INSTALL_API_BASE } else { 'https://api.github.com/repos/mtsu-dev/boite' }
  $downloadBase = if ($env:BOITE_INSTALL_DOWNLOAD_BASE) { $env:BOITE_INSTALL_DOWNLOAD_BASE } else { 'https://github.com/mtsu-dev/boite/releases/download' }
  $channel = if ($Nightly) { 'nightly' } elseif ($env:BOITE_CHANNEL) { $env:BOITE_CHANNEL } else { 'stable' }
  if ($channel -ne 'stable' -and $channel -ne 'nightly') { throw "BOITE_CHANNEL must be stable or nightly, not $channel" }

  $arch = $env:BOITE_INSTALL_ARCH
  if (-not $arch) {
    # A 32-bit PowerShell on 64-bit Windows reports x86 and keeps the real processor here.
    $machine = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    $arch = switch ($machine) { 'AMD64' { 'x64' } 'ARM64' { 'arm64' } default { $machine } }
  }
  if ($arch -ne 'x64') { throw "Boite ships a Windows installer for x64 processors only; this one is $arch" }
  $suffix = '_x64-setup.exe'

  $headers = @{ Accept = 'application/vnd.github+json' }
  function Get-BoiteRelease([string]$Which) {
    try {
      if ($Which -eq 'stable') { return Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "$apiBase/releases/latest" }
      $list = Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "$apiBase/releases?per_page=20"
      # foreach, not the pipeline: Windows PowerShell 5.1 passes a JSON array down a pipe as one object.
      # A nightly's tag holds "-nightly.", as the app's updater decides; a beta is a prerelease too.
      foreach ($item in $list) { if ($item.prerelease -and -not $item.draft -and $item.tag_name -like '*-nightly.*') { return $item } }
      return $null
    } catch {
      return $null
    }
  }
  function Find-Installer($Release) {
    if (-not $Release) { return $null }
    foreach ($item in $Release.assets) { if ($item.name -like "Boite_*$suffix") { return $item } }
    return $null
  }

  $release = Get-BoiteRelease $channel
  if (-not $release) {
    if ($channel -eq 'stable') { throw "found no stable release at $apiBase/releases/latest (none published yet, or no connection); -Nightly takes the newest nightly" }
    throw "found no nightly release at $apiBase/releases (none published yet, or no connection)"
  }
  $tag = $release.tag_name
  $asset = Find-Installer $release
  if (-not $asset) {
    $other = if ($channel -eq 'stable') { 'nightly' } else { 'stable' }
    $hint = if ($channel -eq 'stable') { '-Nightly finds it in the newest nightly' } else { 'running without -Nightly finds it in the stable release' }
    if (Find-Installer (Get-BoiteRelease $other)) { throw "the $channel release $tag has no *$suffix for windows $arch; $hint" }
    throw "the $channel release $tag has no *$suffix for windows $arch, and no channel has one"
  }
  $file = $asset.name
  $url = "$downloadBase/$tag/$file"
  Write-Host "boite-install: channel $channel, release $tag"
  Write-Host "boite-install: file $file for windows $arch"
  Write-Host "boite-install: url $url"

  $tmp = Join-Path ([IO.Path]::GetTempPath()) ("boite-install-" + [Guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Path $tmp | Out-Null
  try {
    $path = Join-Path $tmp $file
    Write-Host "boite-install: downloading $file"
    try { Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $path } catch { throw "could not download ${url}: $($_.Exception.Message)" }
    $sums = Join-Path $tmp 'SHA256SUMS.txt'
    try { Invoke-WebRequest -UseBasicParsing -Uri "$downloadBase/$tag/SHA256SUMS.txt" -OutFile $sums } catch { throw "could not download SHA256SUMS.txt of $tag from $downloadBase/$tag/SHA256SUMS.txt" }
    $expected = $null
    foreach ($line in Get-Content -LiteralPath $sums) {
      $fields = $line.Trim() -split '\s+'
      if ($fields.Count -ge 2 -and ($fields[1] -replace '^\*', '' -replace '^\./', '') -eq $file) { $expected = $fields[0].ToLowerInvariant(); break }
    }
    if (-not $expected) { throw "SHA256SUMS.txt of $tag lists no $file; nothing was installed" }
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant()
    if ($actual -ne $expected) { throw "checksum mismatch for ${file}: SHA256SUMS.txt says $expected, the download is $actual; nothing was installed" }
    Write-Host "boite-install: sha256 checked: $actual"

    # /S is NSIS's silent switch; the installer template reads it through ${Silent}.
    $arguments = if ($Silent) { @('/S') } else { @() }
    $shown = (@("`"$path`"") + $arguments) -join ' '
    if ($DryRun) {
      Write-Host "boite-install: dry run: nothing below is changed"
      Write-Host "boite-install: would run: $shown"
      Write-Host "boite-install: dry run done; nothing was installed"
      return
    }
    Write-Host "boite-install: running: $shown"
    $process = if ($arguments.Count) { Start-Process -FilePath $path -ArgumentList $arguments -Wait -PassThru } else { Start-Process -FilePath $path -Wait -PassThru }
    if ($process.ExitCode -ne 0) { throw "the installer stopped with exit code $($process.ExitCode)" }
    Write-Host "boite-install: installed; start Boite from the Start menu"
  } finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
  }
}

try {
  Install-Boite -Nightly:$Nightly -Silent:$Silent -DryRun:$DryRun
} catch {
  Write-Host "boite-install: $($_.Exception.Message)" -ForegroundColor Red
  # Only a script run as a file sets an exit code; under iex, exit would close the user's window.
  if ($PSCommandPath) { exit 1 }
}
