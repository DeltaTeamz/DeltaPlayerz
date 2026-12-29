param([string]$Root = (Split-Path $PSScriptRoot -Parent), [ValidateSet("debug","release")][string]$Config = "release")
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class U {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rc);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageW")] public static extern IntPtr SendMessageStr(IntPtr hwnd, uint msg, IntPtr w, string l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint code, uint type);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
}
"@

$script:exe = Join-Path $Root "target\$Config\deltaplayerz.exe"
$script:tf = Join-Path $Root "target\testfiles"
$script:shots = Join-Path $Root "target\shots"
# Portable settings file: next to the exe.
$script:settingsPath = Join-Path $Root "target\$Config\DeltaPlayerz.settings.txt"
if (-not (Test-Path $script:shots)) { New-Item -ItemType Directory -Path $script:shots -Force | Out-Null }
$script:results = New-Object System.Collections.ArrayList

# Main window layout (client coordinates) used by the tests.
$script:BTN_PLAY = @(336, 176)
$script:BTN_STOP = @(203, 176)
$script:BTN_PREV = @(260, 176)
$script:BTN_NEXT = @(412, 176)
$script:BTN_REPEAT = @(493, 176)
$script:BTN_ADD = @(480, 220)
$script:BTN_MUTE = @(378, 220)
$script:ROW0_Y = 285
$script:ROW_H = 34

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

function Get-ClientShot($hwnd) {
  $rc = New-Object U+RECT
  [U]::GetWindowRect($hwnd, [ref]$rc) | Out-Null
  $w = $rc.R - $rc.L; $h = $rc.B - $rc.T
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $hdc = $g.GetHdc()
  [U]::PrintWindow($hwnd, $hdc, 2) | Out-Null
  $g.ReleaseHdc($hdc); $g.Dispose()
  return $bmp
}

function Save-Shot($hwnd, $name) {
  $bmp = Get-ClientShot $hwnd
  $p = Join-Path $script:shots $name
  $bmp.Save($p, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

# Counts green pixels in a client-coordinate rectangle of the main window.
# Window border is 3 px and the caption is 26 px for a 560x552 client area.
function Count-Green($hwnd, $x0, $y0, $x1, $y1) {
  $bmp = Get-ClientShot $hwnd
  $n = 0
  for ($y = $y0 + 26; $y -le $y1 + 26; $y += 2) {
    for ($x = $x0 + 3; $x -le $x1 + 3; $x += 2) {
      if ($x -ge $bmp.Width -or $y -ge $bmp.Height) { continue }
      $c = $bmp.GetPixel($x, $y)
      if ($c.G -gt 140 -and ($c.G - $c.R) -gt 50 -and ($c.G - $c.B) -gt 50) { $n++ }
    }
  }
  $bmp.Dispose()
  return $n
}

function Detect-Status($hwnd) {
  $bmp = Get-ClientShot $hwnd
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
    $s = Detect-Status $hwnd
    if ($s -eq $want) { return $true }
    Start-Sleep -Milliseconds 120
    $t += 120
  }
  return $false
}

function Find-Main() { return [U]::FindWindowW("DeltaPlayerzWindow", "DeltaPlayerz") }
function Find-Settings() { return [U]::FindWindowW("DeltaPlayerzSettings", "Settings - DeltaPlayerz") }

function Hotkey-Click($sh, $idx) {
  $btn = [U]::GetDlgItem($sh, 200 + $idx)
  [U]::PostMessageW($btn, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
}

function Start-App($argList, $workDir = $Root) {
  if ($argList) {
    return Start-Process -FilePath $script:exe -ArgumentList $argList -WorkingDirectory $workDir -PassThru
  }
  return Start-Process -FilePath $script:exe -WorkingDirectory $workDir -PassThru
}

function Wait-Window($proc, $ms = 6000) {
  $t = 0
  while ($t -lt $ms) {
    $h = Find-Main
    if ($h -ne [IntPtr]::Zero) { return $h }
    if ($proc.HasExited) { return [IntPtr]::Zero }
    Start-Sleep -Milliseconds 100
    $t += 100
  }
  return [IntPtr]::Zero
}

function Close-App($p, $h) {
  [U]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 900
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
}

# ---------------- Scenario 1: main controls with one 30 s track ----------------
Write-Output "=== Scenario 1: controls ==="
if (Test-Path $script:settingsPath) { Remove-Item $script:settingsPath -Force }
$p = Start-App @("`"$($script:tf)\tone30.mp3`"")
$h = Wait-Window $p
Check "main window opens" ($h -ne [IntPtr]::Zero)
Check "starts playing" (Wait-Status $h "Playing" 4000)
Save-Shot $h "s1_playing.png"
Click $h @BTN_PLAY
Check "pause button pauses" (Wait-Status $h "Paused" 2000)
Save-Shot $h "s1_paused.png"
Click $h @BTN_PLAY
Check "play button resumes" (Wait-Status $h "Playing" 2000)
# seek to about 64% of the 30 s track (progress bar x 180..540)
Click $h 410 124
Start-Sleep -Milliseconds 900
Save-Shot $h "s1_seek.png"
Check "still playing after seek" ((Detect-Status $h) -eq "Playing")
Click $h @BTN_STOP
Check "stop button stops" (Wait-Status $h "Stopped" 2000)
Save-Shot $h "s1_stopped.png"
Click $h @BTN_PLAY
Check "play after stop restarts" (Wait-Status $h "Playing" 2000)
Start-Sleep -Milliseconds 600
Save-Shot $h "s1_restart.png"
# volume 50% (slider x 78..280)
Click $h 179 220
Start-Sleep -Milliseconds 300
Save-Shot $h "s1_volume50.png"
$psFile = if (Test-Path $script:settingsPath) { Get-Content $script:settingsPath -Raw } else { "" }
Check "portable settings saved next to exe" ($psFile -match "volume=0\.500")
Click $h @BTN_MUTE
Start-Sleep -Milliseconds 300
Save-Shot $h "s1_muted.png"
Click $h @BTN_MUTE
Start-Sleep -Milliseconds 300
Save-Shot $h "s1_unmuted.png"
Close-App $p $h
Check "close exits with code 0" ($p.HasExited -and $p.ExitCode -eq 0)

# ---------------- Scenario 2: song list, next/prev, auto-advance ----------------
Write-Output "=== Scenario 2: song list ==="
$p = Start-App @("`"$($script:tf)\tone3_tagged.mp3`"", "`"$($script:tf)\tone3.wav`"")
$h = Wait-Window $p
Check "starts first of two tracks" (Wait-Status $h "Playing" 4000)
Start-Sleep -Milliseconds 500
Save-Shot $h "s2_track1.png"
Click $h @BTN_NEXT
Start-Sleep -Milliseconds 700
Save-Shot $h "s2_next.png"
Check "next keeps playing" ((Detect-Status $h) -eq "Playing")
Click $h @BTN_PREV
Start-Sleep -Milliseconds 500
Save-Shot $h "s2_prev.png"
# wait for end of first track -> should advance to second automatically
Start-Sleep -Milliseconds 3400
Save-Shot $h "s2_autoadvance.png"
Check "auto-advance to next track" ((Detect-Status $h) -eq "Playing")
Start-Sleep -Milliseconds 3600
Check "stops after last track" ((Detect-Status $h) -eq "Stopped")
Save-Shot $h "s2_end.png"
Close-App $p $h

# ---------------- Scenario 2b: repeat mode ----------------
Write-Output "=== Scenario 2b: repeat ==="
if (Test-Path $script:settingsPath) { Remove-Item $script:settingsPath -Force }
$p = Start-App @("`"$($script:tf)\tone3.wav`"")
$h = Wait-Window $p
Check "single track plays" (Wait-Status $h "Playing" 4000)
Click $h @BTN_REPEAT
Start-Sleep -Milliseconds 300
$txt = Get-Content $script:settingsPath -Raw
Check "repeat button switches to All" ($txt -match "repeat=1")
Save-Shot $h "s2b_repeat_all.png"
Click $h @BTN_REPEAT
Start-Sleep -Milliseconds 300
$txt = Get-Content $script:settingsPath -Raw
Check "repeat button switches to One" ($txt -match "repeat=2")
Save-Shot $h "s2b_repeat_one.png"
# 3 s track repeats: after 4.6 s it must still play
Start-Sleep -Milliseconds 4600
Check "repeat one keeps the song playing past its end" ((Detect-Status $h) -eq "Playing")
# Hotkey Numpad9 cycles repeat: One -> Off
$scan9 = [U]::MapVirtualKeyW(0x69, 0)
[U]::keybd_event(0x69, $scan9, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [U]::keybd_event(0x69, $scan9, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 400
$txt = Get-Content $script:settingsPath -Raw
Check "Numpad9 hotkey cycles repeat to Off" ($txt -match "repeat=0")
# repeat Off: the current pass ends and playback stops
Start-Sleep -Milliseconds 4200
Check "with repeat off the song stops at its end" ((Detect-Status $h) -eq "Stopped")
Close-App $p $h

# ---------------- Scenario 3: Add folder dialog, folder load, artwork ----------------
Write-Output "=== Scenario 3: add folder and artwork ==="
$p = Start-App $null
$h = Wait-Window $p
Click $h @BTN_ADD
Start-Sleep -Milliseconds 1200
$dlg = [U]::FindWindowW("#32770", "Select folder")
if ($dlg -eq [IntPtr]::Zero) { $dlg = [U]::FindWindowW("#32770", "Add folder") }
Check "folder picker opens" ($dlg -ne [IntPtr]::Zero)
if ($dlg -ne [IntPtr]::Zero) {
  [U]::PostMessageW($dlg, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 700
  Check "cancelled folder picker leaves app running" (-not $p.HasExited)
}
Close-App $p $h

# Folder shown by command line: all songs load and the first one plays.
$p = Start-App @("`"$($script:tf)\album`"")
$h = Wait-Window $p
Check "folder load starts the first song" (Wait-Status $h "Playing" 4000)
Start-Sleep -Milliseconds 900
Save-Shot $h "s3_folder.png"
# Sorted folder: tone3.wav (no cover), tone30_art.mp3 (green cover), tone3_tagged.mp3.
$bigGreen = Count-Green $h 24 54 166 196
$thumbGreen0 = Count-Green $h 27 273 51 297
Check "song without cover shows the placeholder" ($bigGreen -lt 20)
Check "row without cover shows the note placeholder" ($thumbGreen0 -lt 5)
# Click row 2 (tone30_art.mp3): big artwork and row thumbnail show the cover.
Click $h 200 ($script:ROW0_Y + $script:ROW_H)
Start-Sleep -Milliseconds 900
Save-Shot $h "s3_folder_row2.png"
$bigGreen2 = Count-Green $h 24 54 166 196
$thumbGreen1 = Count-Green $h 27 307 51 331
Check "big artwork shows the cover of the current song" ($bigGreen2 -gt 150)
Check "song list row shows the cover thumbnail" ($thumbGreen1 -gt 10)
Check "app plays the selected folder song" ((Detect-Status $h) -eq "Playing")
Close-App $p $h

# ---------------- Scenario 4: settings, hotkeys, tray ----------------
Write-Output "=== Scenario 4: settings and hotkeys ==="
if (Test-Path $script:settingsPath) { Remove-Item $script:settingsPath -Force }
$p = Start-App @("`"$($script:tf)\tone30.mp3`"")
$h = Wait-Window $p
Check "app playing" (Wait-Status $h "Playing" 4000)
Click $h 494 26
Start-Sleep -Milliseconds 800
$sh = Find-Settings
Check "settings window opens" ($sh -ne [IntPtr]::Zero)
Save-Shot $sh "s4_settings.png"

# Bind Play/Pause to F9
Hotkey-Click $sh 0
Start-Sleep -Milliseconds 300
Save-Shot $sh "s4_capture.png"
[U]::PostMessageW($sh, 0x0100, [IntPtr]0x78, [IntPtr]0) | Out-Null
Start-Sleep -Milliseconds 500
$txt = if (Test-Path $script:settingsPath) { Get-Content $script:settingsPath -Raw } else { "" }
Check "binding saved as F9" ($txt -match "hotkey\.play_pause=F9")
Save-Shot $sh "s4_bound.png"

# Press F9 globally -> pause
$scan = [U]::MapVirtualKeyW(0x78, 0)
[U]::keybd_event(0x78, $scan, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[U]::keybd_event(0x78, $scan, 2, [UIntPtr]::Zero)
Check "F9 hotkey pauses playback" (Wait-Status $h "Paused" 2500)
[U]::keybd_event(0x78, $scan, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[U]::keybd_event(0x78, $scan, 2, [UIntPtr]::Zero)
Check "F9 hotkey resumes playback" (Wait-Status $h "Playing" 2500)

# Conflict: another process holds F10
$holder = Start-Process -FilePath "powershell.exe" -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", (Join-Path $PSScriptRoot "holdkey.ps1")) -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 1500
Hotkey-Click $sh 1
Start-Sleep -Milliseconds 250
[U]::PostMessageW($sh, 0x0100, [IntPtr]0x79, [IntPtr]0) | Out-Null
Start-Sleep -Milliseconds 500
$txt = Get-Content $script:settingsPath -Raw
Check "conflict binding saved as F10" ($txt -match "hotkey\.previous=F10")
Save-Shot $sh "s4_conflict.png"
if (-not $holder.HasExited) { Stop-Process -Id $holder.Id -Force }

# Duplicate: bind Next to F9 (same as Play/Pause)
Hotkey-Click $sh 3
Start-Sleep -Milliseconds 250
[U]::PostMessageW($sh, 0x0100, [IntPtr]0x78, [IntPtr]0) | Out-Null
Start-Sleep -Milliseconds 500
$txt = Get-Content $script:settingsPath -Raw
Check "duplicate binding saved as F9" ($txt -match "hotkey\.next=F9")
Save-Shot $sh "s4_duplicate.png"

# Repeat action is the 10th row (index 9): bind it to F11 and check status row exists
Check "repeat hotkey row exists" ([U]::GetDlgItem($sh, 209) -ne [IntPtr]::Zero -and [U]::GetDlgItem($sh, 309) -ne [IntPtr]::Zero)

# Reset defaults
[U]::PostMessageW([U]::GetDlgItem($sh, 150), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 500
$txt = Get-Content $script:settingsPath -Raw
Check "reset restores Numpad defaults" (($txt -match "hotkey\.play_pause=Numpad0") -and ($txt -match "hotkey\.close_to_tray=Numpad8") -and ($txt -match "hotkey\.repeat=Numpad9"))
Save-Shot $sh "s4_reset.png"

# Numpad 5 = mute via default hotkey
$scan5 = [U]::MapVirtualKeyW(0x65, 0)
[U]::keybd_event(0x65, $scan5, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[U]::keybd_event(0x65, $scan5, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 400
Save-Shot $h "s4_numpad5_muted.png"
[U]::keybd_event(0x65, $scan5, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[U]::keybd_event(0x65, $scan5, 2, [UIntPtr]::Zero)

# Enable close to tray and minimize to tray with real checkbox clicks
$cbClose = [U]::GetDlgItem($sh, 102)
$cbMin = [U]::GetDlgItem($sh, 101)
[U]::PostMessageW($cbClose, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 250
[U]::PostMessageW($cbMin, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 300
$txt = Get-Content $script:settingsPath -Raw
Check "close_to_tray setting saved" ($txt -match "close_to_tray=1")
Check "minimize_to_tray setting saved" ($txt -match "minimize_to_tray=1")
[U]::PostMessageW($sh, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 400
Check "settings window hidden on close" (-not [U]::IsWindowVisible($sh))

# Close to tray
[U]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 500
Check "close to tray hides window" ((-not [U]::IsWindowVisible($h)) -and (-not $p.HasExited))
# Tray click restores
$lpTray = [IntPtr]0x0202
[U]::PostMessageW($h, 0x8002, [IntPtr]1, $lpTray) | Out-Null
Start-Sleep -Milliseconds 400
Check "tray click restores window" ([U]::IsWindowVisible($h))
# Minimize to tray
[U]::PostMessageW($h, 0x0112, [IntPtr]0xF020, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 500
Check "minimize to tray hides window" ((-not [U]::IsWindowVisible($h)) -and (-not $p.HasExited))
[U]::PostMessageW($h, 0x8002, [IntPtr]1, $lpTray) | Out-Null
Start-Sleep -Milliseconds 400
# Numpad 7 = minimize to tray, Numpad 8 = close to tray
$scan7 = [U]::MapVirtualKeyW(0x67, 0)
[U]::keybd_event(0x67, $scan7, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [U]::keybd_event(0x67, $scan7, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 400
Check "Numpad7 hotkey hides to tray" ((-not [U]::IsWindowVisible($h)) -and (-not $p.HasExited))
[U]::PostMessageW($h, 0x8002, [IntPtr]1, $lpTray) | Out-Null
Start-Sleep -Milliseconds 400
$scan8 = [U]::MapVirtualKeyW(0x68, 0)
[U]::keybd_event(0x68, $scan8, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [U]::keybd_event(0x68, $scan8, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 400
Check "Numpad8 hotkey hides to tray" ((-not [U]::IsWindowVisible($h)) -and (-not $p.HasExited))
[U]::PostMessageW($h, 0x8002, [IntPtr]1, $lpTray) | Out-Null
Start-Sleep -Milliseconds 300

# Turn close-to-tray off so the final close exits
Click $h 494 26
Start-Sleep -Milliseconds 600
$sh = Find-Settings
$cbClose = [U]::GetDlgItem($sh, 102)
[U]::PostMessageW($cbClose, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 300
[U]::PostMessageW($sh, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 300
[U]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 900
Check "close exits when close_to_tray is off" ($p.HasExited -and $p.ExitCode -eq 0)
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }

# restore defaults for later runs
if (Test-Path $script:settingsPath) { Remove-Item $script:settingsPath -Force }

Write-Output "=== SUMMARY ==="
$script:results | ForEach-Object { Write-Output $_ }
$fails = ($script:results | Where-Object { $_ -like "FAIL*" }).Count
Write-Output "FAILURES=$fails"
