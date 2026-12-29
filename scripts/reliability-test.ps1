param([string]$Root = (Split-Path $PSScriptRoot -Parent), [ValidateSet("debug","release")][string]$Config = "release")
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class U {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rc);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] public static extern IntPtr SendMessageStr(IntPtr hwnd, uint msg, IntPtr w, string l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
}
"@
$exe = Join-Path $Root "target\$Config\deltaplayerz.exe"
$tf = Join-Path $Root "target\testfiles"
$shots = Join-Path $Root "target\shots"
$script:results = New-Object System.Collections.ArrayList
function Check($name, $ok) {
  $script:results.Add("$(if ($ok) { 'PASS' } else { 'FAIL' }): $name") | Out-Null
  Write-Output "$(if ($ok) { 'PASS' } else { 'FAIL' }): $name"
}
function Click($hwnd, $x, $y) {
  $lp = [IntPtr](($x -band 0xFFFF) -bor (($y -band 0xFFFF) -shl 16))
  [U]::PostMessageW($hwnd, 0x0201, [IntPtr]::Zero, $lp) | Out-Null
  Start-Sleep -Milliseconds 40
  [U]::PostMessageW($hwnd, 0x0202, [IntPtr]::Zero, $lp) | Out-Null
}
function Shot($hwnd, $name) {
  $rc = New-Object U+RECT
  [U]::GetWindowRect($hwnd, [ref]$rc) | Out-Null
  $bmp = New-Object System.Drawing.Bitmap ($rc.R - $rc.L), ($rc.B - $rc.T)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
  [U]::PrintWindow($hwnd, $hdc, 2) | Out-Null
  $g.ReleaseHdc($hdc); $g.Dispose()
  $bmp.Save((Join-Path $shots $name), [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}
function Detect-Status($hwnd) {
  $rc = New-Object U+RECT
  [U]::GetWindowRect($hwnd, [ref]$rc) | Out-Null
  $bmp = New-Object System.Drawing.Bitmap ($rc.R - $rc.L), ($rc.B - $rc.T)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
  [U]::PrintWindow($hwnd, $hdc, 2) | Out-Null
  $g.ReleaseHdc($hdc); $g.Dispose()
  $green = 0; $amber = 0; $red = 0
  for ($y = 40; $y -le 74; $y++) {
    for ($x = 205; $x -le 475; $x++) {
      if ($x -ge $bmp.Width -or $y -ge $bmp.Height) { continue }
      $c = $bmp.GetPixel($x, $y)
      if ($c.G - $c.R -gt 25 -and $c.G - $c.B -gt 20 -and $c.G -gt 110) { $green++ }
      elseif ($c.R - $c.G -gt 50 -and $c.R - $c.B -gt 50 -and [Math]::Abs($c.G - $c.B) -lt 25 -and $c.R -gt 140) { $red++ }
      elseif ($c.R - $c.G -gt 15 -and $c.G - $c.B -gt 35 -and $c.R -gt 150) { $amber++ }
    }
  }
  $bmp.Dispose()
  if ($green -gt 4) { return "Playing" }
  if ($red -gt 4) { return "Error" }
  if ($amber -gt 4) { return "Paused" }
  return "Stopped"
}
function Wait-Status($hwnd, $want, $timeoutMs = 3000) {
  $t = 0
  while ($t -lt $timeoutMs) {
    if ((Detect-Status $hwnd) -eq $want) { return $true }
    Start-Sleep -Milliseconds 120; $t += 120
  }
  return $false
}
function Find-Main() { return [U]::FindWindowW("DeltaPlayerzWindow", "DeltaPlayerz") }
function Wait-Window($proc, $ms = 6000) {
  $t = 0
  while ($t -lt $ms) {
    $h = Find-Main
    if ($h -ne [IntPtr]::Zero) { return $h }
    if ($proc.HasExited) { return [IntPtr]::Zero }
    Start-Sleep -Milliseconds 100; $t += 100
  }
  return [IntPtr]::Zero
}
function Start-App($argList, $workDir = $Root) {
  if ($argList) { return Start-Process -FilePath $exe -ArgumentList $argList -WorkingDirectory $workDir -PassThru }
  return Start-Process -FilePath $exe -WorkingDirectory $workDir -PassThru
}
function Close-App($p, $h) {
  [U]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 900
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
}

Write-Output "=== Corrupted and unsupported files ==="
foreach ($f in @("corrupt.mp3", "notaudio.mp3")) {
  $p = Start-App @("`"$tf\$f`"")
  $h = Wait-Window $p
  $ok = Wait-Status $h "Error" 4000
  Check "$f shows an error" $ok
  Shot $h ("r_" + ($f -replace '\.', '_') + ".png")
  Close-App $p $h
}

Write-Output "=== Missing file ==="
# Start with the album folder (sorted: tone3.wav, tone30_art.mp3, tone3_tagged.mp3),
# delete tone3_tagged.mp3 while the list holds it, then click its row.
$album = Join-Path $tf "album"
$p = Start-App @("`"$album`"")
$h = Wait-Window $p
Check "folder load plays" (Wait-Status $h "Playing" 4000)
Rename-Item (Join-Path $album "tone3_tagged.mp3") "tone3_tagged.bak" -Force
Start-Sleep -Milliseconds 300
# Row 3 (index 2) is tone3_tagged.mp3: y = 268 + 2*34 + 17
Click $h 200 353
Check "missing file shows an error" (Wait-Status $h "Error" 2500)
Shot $h "r_missing.png"
Rename-Item (Join-Path $album "tone3_tagged.bak") "tone3_tagged.mp3" -Force
Close-App $p $h

Write-Output "=== Rapid play/pause ==="
$p = Start-App @("`"$tf\tone30.mp3`"")
$h = Wait-Window $p
Check "starts playing" (Wait-Status $h "Playing" 4000)
for ($i = 0; $i -lt 30; $i++) {
  Click $h 336 176
  Start-Sleep -Milliseconds 25
}
Start-Sleep -Milliseconds 500
Check "alive after 30 rapid play/pause clicks" (-not $p.HasExited)
$okState = $false
for ($t = 0; $t -lt 1500 -and -not $okState; $t += 150) {
  $st = Detect-Status $h
  if ($st -eq "Playing" -or $st -eq "Paused") { $okState = $true } else { Start-Sleep -Milliseconds 150 }
}
Check "status is valid after rapid clicks" $okState
Click $h 203 176
Check "app still responds after rapid clicks" ((Wait-Status $h "Stopped" 2000) -and (-not $p.HasExited))
Close-App $p $h

Write-Output "=== Repeated seek ==="
$p = Start-App @("`"$tf\tone30.mp3`"")
$h = Wait-Window $p
Check "starts playing" (Wait-Status $h "Playing" 4000)
Click $h 336 176
Check "paused before seek" (Wait-Status $h "Paused" 2000)
# progress bar spans x 180..540
Click $h 216 124
Start-Sleep -Milliseconds 300
Click $h 468 124
Start-Sleep -Milliseconds 300
Click $h 360 124
Start-Sleep -Milliseconds 400
Shot $h "r_seek_paused.png"
Check "seek while paused keeps paused" ((Detect-Status $h) -eq "Paused")
Click $h 336 176
Check "resume after paused seek" (Wait-Status $h "Playing" 2000)
for ($i = 0; $i -lt 4; $i++) {
  Click $h 468 124
  Start-Sleep -Milliseconds 180
  Click $h 216 124
  Start-Sleep -Milliseconds 180
}
Check "still playing after repeated seeks" (Wait-Status $h "Playing" 1500)
Click $h 520 124
Check "playing near the end" (Wait-Status $h "Playing" 1500)
Start-Sleep -Milliseconds 8200
Check "stops at end after seek near end" ((Detect-Status $h) -eq "Stopped")
Close-App $p $h

Write-Output "=== Media keys through messages ==="
$p = Start-App @("`"$tf\tone30.mp3`"")
$h = Wait-Window $p
Check "starts playing" (Wait-Status $h "Playing" 4000)
# APPCOMMAND_MEDIA_PLAY_PAUSE = 14
[U]::PostMessageW($h, 0x0319, [IntPtr]::Zero, [IntPtr](14 -shl 16)) | Out-Null
Check "WM_APPCOMMAND play/pause pauses" (Wait-Status $h "Paused" 2000)
[U]::PostMessageW($h, 0x0319, [IntPtr]::Zero, [IntPtr](14 -shl 16)) | Out-Null
Check "WM_APPCOMMAND play/pause resumes" (Wait-Status $h "Playing" 2000)
[U]::PostMessageW($h, 0x0319, [IntPtr]::Zero, [IntPtr](13 -shl 16)) | Out-Null
Check "WM_APPCOMMAND stop stops" (Wait-Status $h "Stopped" 2000)
Close-App $p $h

Write-Output "=== Large playlist (500 tracks) ==="
$manyDir = Join-Path $tf "many"
$names = Get-ChildItem $manyDir -Filter "track*.wav" | Sort-Object Name | ForEach-Object { $_.Name }
$p = Start-App $names $manyDir
$h = Wait-Window $p
Check "500-track playlist plays first track" (Wait-Status $h "Playing" 5000)
Start-Sleep -Milliseconds 300
Shot $h "r_many_top.png"
# wheel down 3 lines
for ($i = 0; $i -lt 3; $i++) {
  [U]::PostMessageW($h, 0x020A, [IntPtr](([int]-120 -band 0xFFFF) -shl 16), [IntPtr]((200 -bor (400 -shl 16)))) | Out-Null
  Start-Sleep -Milliseconds 60
}
Start-Sleep -Milliseconds 300
Shot $h "r_many_scrolled.png"
Click $h 200 (268 + 2 * 34 + 17)
Start-Sleep -Milliseconds 400
Check "app alive with 500 tracks" (-not $p.HasExited)
Shot $h "r_many_clicked.png"
Close-App $p $h

Write-Output "=== Repeated open and close ==="
$ok = 0
for ($i = 0; $i -lt 5; $i++) {
  $p = Start-App @("`"$tf\tone3.wav`"")
  $h = Wait-Window $p
  if ($h -eq [IntPtr]::Zero) { continue }
  [U]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  $t = 0
  while ($t -lt 3000 -and -not $p.HasExited) { Start-Sleep -Milliseconds 100; $t += 100 }
  if ($p.HasExited -and $p.ExitCode -eq 0) { $ok++ } else { Stop-Process -Id $p.Id -Force }
}
Check "5 of 5 open/close cycles exit cleanly" ($ok -eq 5)

Write-Output "=== SUMMARY ==="
$fails = ($script:results | Where-Object { $_ -like "FAIL*" }).Count
Write-Output "TOTAL=$($script:results.Count) FAILURES=$fails"
