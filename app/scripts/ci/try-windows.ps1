# Runs the built app on Windows and checks what a person would otherwise have to:
# that it floats on top, lets clicks through except on the handle, sees a playing
# song, and quits cleanly.
param([Parameter(Mandatory)] [string] $Out)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..\..')
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Win {
  public struct Point { public int X, Y; }
  public struct Rect { public int L, T, R, B; }
  delegate bool Each(IntPtr w, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr p);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out Rect r);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr w, int i);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr w, uint f);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((w, p) => { uint q; Rect r; GetWindowThreadProcessId(w, out q);
      if (q == pid && IsWindowVisible(w) && GetWindowRect(w, out r) && r.R - r.L > 300 && r.B - r.T > 100) { found = w; return false; }
      return true; }, IntPtr.Zero);
    return found;
  }
  public static string All(uint pid) {
    var s = new StringBuilder();
    EnumWindows((w, p) => { uint q; Rect r; GetWindowThreadProcessId(w, out q); GetWindowRect(w, out r);
      if (q == pid) s.AppendLine(string.Format("window {0} visible {1} at {2},{3} to {4},{5}", w, IsWindowVisible(w), r.L, r.T, r.R, r.B));
      return true; }, IntPtr.Zero);
    return s.ToString();
  }
  public static IntPtr At(int x, int y) { return GetAncestor(WindowFromPoint(new Point { X = x, Y = y }), 2); }
}
'@
[Win]::SetProcessDPIAware() | Out-Null
$script:failed = $false
function Check($name, $passed) {
  if ($passed) { "ok   $name" } else { "FAIL $name"; $script:failed = $true }
}
function Shot($name) {
  $b = [Windows.Forms.SystemInformation]::VirtualScreen
  $i = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($i)
  $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
  $i.Save("$Out\$name.png"); $g.Dispose(); $i.Dispose()
}
function Rect { $r = New-Object Win+Rect; [Win]::GetWindowRect($script:w, [ref] $r) | Out-Null; $r }
function Hover($x, $y) { [Win]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 600 }
function Drag([int] $x, [int] $y, [int] $dx, [int] $dy) {
  Hover $x $y
  [Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 100
  foreach ($i in 1..20) { [Win]::SetCursorPos($x + $dx * $i / 20, $y + $dy * $i / 20) | Out-Null; Start-Sleep -Milliseconds 30 }
  [Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 800
}

'== Song detection'
# Pretends to be a music player.
$null = [Windows.Media.Playback.MediaPlayer, Windows.Media, ContentType = WindowsRuntime]
$player = New-Object Windows.Media.Playback.MediaPlayer
$player.CommandManager.IsEnabled = $false
$smtc = $player.SystemMediaTransportControls
$smtc.IsEnabled = $true; $smtc.IsPlayEnabled = $true; $smtc.IsPauseEnabled = $true
$smtc.DisplayUpdater.Type = 'Music'
$smtc.DisplayUpdater.MusicProperties.Title = 'Glasshouse Tide'
$smtc.DisplayUpdater.MusicProperties.Artist = 'The Paper Lanterns'
$smtc.DisplayUpdater.Update()
$smtc.PlaybackStatus = 'Playing'
Start-Sleep 2
cargo build -q --locked -p lytra-song-source --example watch
$seen = & target\debug\examples\watch.exe 6
$seen
Check 'sees a song another app is playing' ("$seen" -match '"title":"Glasshouse Tide"')

'== Window'
$back = New-Object Windows.Forms.Form -Property @{ FormBorderStyle = 'None'; WindowState = 'Maximized'; BackColor = 'DarkRed' }
$back.Show(); [Windows.Forms.Application]::DoEvents()
$watch = [Diagnostics.Stopwatch]::StartNew()
$lytra = Start-Process target\release\lytra.exe '--sample' -PassThru -RedirectStandardError "$Out\app.log"
# The first start on a new machine can be slow while WebView2 sets itself up.
do {
  Start-Sleep -Milliseconds 250; [Windows.Forms.Application]::DoEvents()
  $script:w = [Win]::Find($lytra.Id)
} while ($w -eq [IntPtr]::Zero -and -not $lytra.HasExited -and $watch.Elapsed.TotalSeconds -lt 60)
"waited $([int] $watch.Elapsed.TotalSeconds) s"
Check 'the window is on screen' ($w -ne [IntPtr]::Zero)
if ($w -eq [IntPtr]::Zero) {
  Shot 'missing'
  "exited: $($lytra.HasExited) $($lytra.ExitCode)"
  Get-Content "$Out\app.log"
  [Win]::All($lytra.Id)
  Get-CimInstance Win32_Process | Where-Object ParentProcessId -eq $lytra.Id | Select-Object Name, ProcessId
  exit 1
}
Start-Sleep 5; [Windows.Forms.Application]::DoEvents()
$r = Rect; "Lytra at $($r.L),$($r.T) to $($r.R),$($r.B)"
Check 'always on top' (([Win]::GetWindowLong($w, -20) -band 8) -ne 0)
Shot 'window'
$image = [Drawing.Bitmap]::FromFile("$Out\window.png")
# The glass is almost clear and whitens what is behind only a little. It is rounded, so the very corner of the window shows what is behind.
$corner = $image.GetPixel($r.R - 2, $r.B - 2); $glass = $image.GetPixel(($r.L + $r.R) / 2, $r.T + 12)
$image.Dispose()
"corner $corner, glass $glass"
Check 'the window is transparent around the glass' ([Math]::Abs($corner.R - 139) -lt 16 -and $corner.G -lt 16 -and $corner.B -lt 16 -and $glass.G -gt 40)
Hover ([int](($r.L + $r.R) / 2)) ([int](($r.T + $r.B) / 2))
Check 'the lyrics let clicks through' ([Win]::At(($r.L + $r.R) / 2, ($r.T + $r.B) / 2) -ne $w)
Hover ($r.L + 14) ($r.T + 14)
Check 'the handle takes clicks' ([Win]::At($r.L + 14, $r.T + 14) -eq $w)
[Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80
[Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 800
Shot 'resizing'
Drag ($r.L + 5) ([int](($r.T + $r.B) / 2)) 60 0
$s = Rect; "Lytra at $($s.L),$($s.T) to $($s.R),$($s.B)"
Check 'dragging the left edge resizes and keeps the right edge' ([Math]::Abs($s.L - $r.L - 60) -lt 5 -and [Math]::Abs($s.R - $r.R) -lt 5)
Hover ($s.L + 14) ($s.T + 14)
[Win]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80
[Win]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 800
Drag ($s.L + 14) ($s.T + 14) -40 -120
$m = Rect; "Lytra at $($m.L),$($m.T) to $($m.R),$($m.B)"
Check 'dragging the handle moves the window' ([Math]::Abs($m.L - $s.L + 40) -lt 12 -and [Math]::Abs($m.T - $s.T + 120) -lt 12)
Shot 'moved'

'== CPU over 20 seconds, percent of one core'
function Family { $all = Get-CimInstance Win32_Process; $ids = @($lytra.Id)
  do { $n = $ids.Count; $ids = @($all | Where-Object { $ids -contains $_.ProcessId -or $ids -contains $_.ParentProcessId } | ForEach-Object ProcessId) } while ($ids.Count -ne $n)
  Get-Process -Id $ids -ErrorAction SilentlyContinue }
# Copied now, because process objects read their times only when asked.
$before = @{}; Family | ForEach-Object { $before[[int] $_.Id] = $_.TotalProcessorTime.TotalSeconds }
Start-Sleep 20
$total = 0
Family | ForEach-Object { if ($before.ContainsKey([int] $_.Id)) {
  $used = ($_.TotalProcessorTime.TotalSeconds - $before[[int] $_.Id]) * 5; $total += $used
  '{0,-20} {1,6:n1}%  {2,5:n0} MB' -f $_.ProcessName, $used, ($_.WorkingSet64 / 1MB) } }
'total {0:n1}%' -f $total
Check 'still running' (-not $lytra.HasExited)
Stop-Process $lytra; Start-Sleep 3
$watch.Restart()
$again = Start-Process target\release\lytra.exe '--sample' -PassThru
do { Start-Sleep -Milliseconds 100 } while ([Win]::Find($again.Id) -eq [IntPtr]::Zero -and $watch.Elapsed.TotalSeconds -lt 60)
'second start: {0:n1} s' -f $watch.Elapsed.TotalSeconds
Check 'opens within 10 seconds the second time' ($watch.Elapsed.TotalSeconds -lt 10)
Stop-Process $again
$back.Close()
if ($script:failed) { exit 1 }
