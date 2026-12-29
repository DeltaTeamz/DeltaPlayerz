Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class H {
  [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr hwnd, int id, uint mods, uint vk);
}
"@
# Register F10 so DeltaPlayerz sees a conflict.
[H]::RegisterHotKey([IntPtr]::Zero, 1, 0x4000, 0x79) | Out-Null
Start-Sleep -Seconds 20
