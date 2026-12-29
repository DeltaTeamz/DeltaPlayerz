# Measures DeltaPlayerz performance on this machine.
#   - Startup time (process start until the main window is visible)
#   - Idle memory and CPU (no track playing)
#   - Playback memory and CPU (MP3 test tone)
#   - Executable size
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts\measure.ps1 -Exe target\release\deltaplayerz.exe -Media target\testfiles\tone30.mp3
param(
  [string]$Exe = "target\release\deltaplayerz.exe",
  [string]$Media = "target\testfiles\tone30.mp3",
  [int]$IdleSeconds = 5,
  [int]$PlaySeconds = 5
)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class M {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
}
"@
$exePath = (Resolve-Path $Exe).Path
$mediaPath = (Resolve-Path $Media).Path

function Measure-Startup($arg) {
  $times = @()
  for ($i = 0; $i -lt 3; $i++) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    if ($arg) { $p = Start-Process -FilePath $exePath -ArgumentList "`"$arg`"" -PassThru }
    else { $p = Start-Process -FilePath $exePath -PassThru }
    while ($true) {
      $h = [M]::FindWindowW("DeltaPlayerzWindow", "DeltaPlayerz")
      if ($h -ne [IntPtr]::Zero) { break }
      if ($p.HasExited) { break }
      Start-Sleep -Milliseconds 5
    }
    $sw.Stop()
    $times += $sw.Elapsed.TotalMilliseconds
    Start-Sleep -Milliseconds 400
    $h = [M]::FindWindowW("DeltaPlayerzWindow", "DeltaPlayerz")
    if ($h -ne [IntPtr]::Zero) { [M]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
    if (-not $p.HasExited) { Start-Sleep -Milliseconds 700; if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force } }
  }
  return $times
}

function Cpu-Seconds($proc) {
  $proc.Refresh(); return $proc.TotalProcessorTime.TotalSeconds
}

function Measure-Usage($arg, $seconds, $label) {
  if ($arg) { $p = Start-Process -FilePath $exePath -ArgumentList "`"$arg`"" -PassThru }
  else { $p = Start-Process -FilePath $exePath -PassThru }
  Start-Sleep -Milliseconds 2500
  $p.Refresh()
  $ws = $p.WorkingSet64 / 1MB
  $priv = $p.PrivateMemorySize64 / 1MB
  $cpu0 = Cpu-Seconds $p
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  Start-Sleep -Seconds $seconds
  $sw.Stop()
  $cpu1 = Cpu-Seconds $p
  $cpuPct = (($cpu1 - $cpu0) / $sw.Elapsed.TotalSeconds) * 100.0
  $h = [M]::FindWindowW("DeltaPlayerzWindow", "DeltaPlayerz")
  if ($h -ne [IntPtr]::Zero) { [M]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
  Start-Sleep -Milliseconds 900
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
  "{0}: working set {1:N1} MB, private {2:N1} MB, CPU {3:N2}% of one core over {4} s" -f $label, $ws, $priv, $cpuPct, $seconds
}

# Keep the portable settings file near the exe out of the measurement.
$cfg = Join-Path (Split-Path $exePath -Parent) "DeltaPlayerz.settings.txt"
$legacy = Join-Path $env:APPDATA "DeltaPlayerz\settings.txt"
if (Test-Path $cfg) { Remove-Item $cfg -Force }
if (Test-Path $legacy) { Remove-Item $legacy -Force }

$size = (Get-Item $exePath).Length
"Exe: {0} - {1:N0} bytes ({2:N1} KB)" -f (Split-Path $exePath -Leaf), $size, ($size / 1KB)
$st = Measure-Startup $null
"Startup (no track): {0:N0} ms (runs: {1})" -f (($st | Measure-Object -Average).Average), (($st | ForEach-Object { "{0:N0}" -f $_ }) -join ", ")
$st2 = Measure-Startup $mediaPath
"Startup (with track): {0:N0} ms (runs: {1})" -f (($st2 | Measure-Object -Average).Average), (($st2 | ForEach-Object { "{0:N0}" -f $_ }) -join ", ")
Measure-Usage $null $IdleSeconds "Idle"
Measure-Usage $mediaPath $PlaySeconds "Playback"
if (Test-Path $cfg) { Remove-Item $cfg -Force }
