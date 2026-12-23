# Boite shell integration: marks prompts and commands for the terminal.
if ($Global:__BoiteIntegration) { return }
$Global:__BoiteIntegration = $true
$Global:__BoiteE = [char]27
$Global:__BoiteB = [char]7
$Global:__BoitePrompt = $function:prompt
$Global:__BoiteHistory = (Get-History -Count 1).Id
function Global:prompt {
  $ok = $Global:?
  $code = $Global:LASTEXITCODE
  $e = $Global:__BoiteE; $b = $Global:__BoiteB
  $out = ''
  $last = (Get-History -Count 1).Id
  if ($null -ne $last -and $last -ne $Global:__BoiteHistory) {
    $Global:__BoiteHistory = $last
    $status = if ($ok) { 0 } elseif ($code -is [int] -and $code -ne 0) { $code } else { 1 }
    $out += "$e]133;D;$status$b"
  }
  $out += "$e]133;A$b"
  $loc = $ExecutionContext.SessionState.Path.CurrentLocation
  if ($loc.Provider.Name -eq 'FileSystem') { $out += "$e]633;P;Cwd=$($loc.ProviderPath)$b" }
  $text = (& $Global:__BoitePrompt) -join ''
  $Global:LASTEXITCODE = $code
  "$out$text$e]133;B$b"
}
if (Get-Command PSConsoleHostReadLine -ErrorAction SilentlyContinue) {
  $Global:__BoiteReadLine = $function:PSConsoleHostReadLine
  function Global:PSConsoleHostReadLine {
    $line = & $Global:__BoiteReadLine
    if (-not [string]::IsNullOrWhiteSpace($line)) { [Console]::Write("$($Global:__BoiteE)]133;C$($Global:__BoiteB)") }
    $line
  }
}
# PSReadLine takes its path from the profile folder, never from $env:APPDATA: a test names another file here.
if ($env:BOITE_TERMINAL_HISTORY) { try { Set-PSReadLineOption -HistorySavePath $env:BOITE_TERMINAL_HISTORY } catch {} }
try { $path = (Get-PSReadLineOption).HistorySavePath } catch { $path = $null }
if ($path) { [Console]::Write("$($Global:__BoiteE)]633;P;HistoryFile=$path$($Global:__BoiteB)") }
