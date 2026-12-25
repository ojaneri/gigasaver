<#
Measures battery draw in each GigaSaver mode, idle and under a repeatable CPU load.
Run on battery, with GigaSaver closed and the laptop left alone:  pwsh bench/run.ps1
It uses its own copy of the app and settings, and restores Windows at the end.
The load is exempt from throttling, so it stands for the app you are using.
#>
param([int]$Settle = 65, [int]$Measure = 110, [int]$Rounds = 2, [string[]]$Only, [string]$Out = "$PSScriptRoot/results.csv")
$ErrorActionPreference = 'Stop'
[cultureinfo]::CurrentCulture = [cultureinfo]::InvariantCulture
$root = Split-Path $PSScriptRoot; $dir = "$root/target/bench"
if (Get-Process GigaSaver -ErrorAction SilentlyContinue) { throw 'Close GigaSaver first.' }
function Get-Battery { Get-CimInstance -Namespace root/wmi BatteryStatus | Select-Object -First 1 }
function Get-Brightness { (Get-CimInstance -Namespace root/wmi WmiMonitorBrightness -ErrorAction SilentlyContinue).CurrentBrightness }
function Set-Brightness([int]$v) { Get-CimInstance -Namespace root/wmi WmiMonitorBrightnessMethods | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{ Timeout = [uint32]0; Brightness = [byte]$v } | Out-Null }
Add-Type -Namespace Bench -Name In -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct L { public uint s, t; }
[DllImport("user32")] static extern bool GetLastInputInfo(ref L l);
public static double Idle() { var l = new L { s = 8 }; GetLastInputInfo(ref l); return unchecked((uint)System.Environment.TickCount - l.t) / 1000.0; }
'@
if ((Get-Battery).PowerOnline) { throw 'Unplug the charger first.' }

New-Item -ItemType Directory -Force $dir | Out-Null
& "$((Get-Command rustc -ErrorAction SilentlyContinue)?.Source ?? "$env:USERPROFILE\.cargo\bin\rustc.exe")" -O "$PSScriptRoot/load.rs" -o "$dir/load.exe"
if ($LASTEXITCODE) { throw 'Could not build the load generator.' }
Copy-Item "$root/GigaSaver.exe" $dir -Force
Remove-Item "$dir/GigaSaver.ini*" -ErrorAction SilentlyContinue
'load.exe' | Set-Content "$dir/exceptions.txt"

$cells = 'idle/std', 'idle/eco', 'idle/eco-same-brightness', 'paced/std', 'paced/eco', 'paced/eco-same-brightness', 'full/perf', 'full/std', 'full/eco'
if ($Only) { $cells = $Only -split ',' }
$start = Get-Brightness; $rows = @()
$app = Start-Process "$dir/GigaSaver.exe" '--std --hidden' -PassThru; Start-Sleep 2
try {
    foreach ($round in 1..$Rounds) {
        # Every other round runs backwards, so battery and temperature drift cancel out.
        $order = if ($round % 2) { $cells } else { $cells[($cells.Count - 1)..0] }
        foreach ($cell in $order) {
            $load, $mode = $cell -split '/'
            # Back to Standard first: entering a mode that is already active would keep a changed brightness.
            & "$dir/GigaSaver.exe" --std; Start-Sleep 2; Set-Brightness $start
            & "$dir/GigaSaver.exe" "--$(($mode -split '-')[0])"; Start-Sleep 2
            if ($mode -eq 'eco-same-brightness') { Set-Brightness $start }
            $log = "$dir/load.txt"; $secs = $Settle + $Measure
            $p = Start-Process "$dir/load.exe" "$load $secs" -PassThru -NoNewWindow -RedirectStandardOutput $log
            Start-Sleep $Settle
            $a = Get-Battery; $clock = [Diagnostics.Stopwatch]::StartNew(); $watts = @(); $touched = 0
            while ($clock.Elapsed.TotalSeconds -lt $Measure - 3) {
                Start-Sleep 3; $b = Get-Battery
                if ($b.PowerOnline) { throw 'Charger connected during the run.' }
                $watts += $b.DischargeRate / 1000; if ([Bench.In]::Idle() -lt 3) { $touched++ }
            }
            $hours = $clock.Elapsed.TotalHours; $light = Get-Brightness
            if ($app.HasExited) { throw 'GigaSaver exited unexpectedly.' }
            $p.WaitForExit(); $units, $late = (Get-Content $log) -split ','
            $row = [pscustomobject]@{
                round = $round; load = $load; mode = $mode; brightness = $light
                gauge_w = [Math]::Round(($watts | Measure-Object -Average).Average, 3)
                capacity_w = [Math]::Round(($a.RemainingCapacity - $b.RemainingCapacity) / 1000 / $hours, 3)
                gauge_steps = ($watts | Select-Object -Unique).Count
                units_per_s = [Math]::Round([double]$units / $secs, 1); late = [int]$late
                input_samples = $touched; charge_wh = $b.RemainingCapacity / 1000
            }
            $rows += $row; $rows | Export-Csv $Out -NoTypeInformation -UseQuotes AsNeeded
            '{0} {1,-26} {2,6} W  {3,6} W  {4,7} units/s  late {5}  input {6}' -f $round, $cell, $row.gauge_w, $row.capacity_w, $row.units_per_s, $late, $touched
        }
    }
    $app.Refresh(); 'app: {0:n1} MB private, {1} handles, {2:n2} s CPU' -f ($app.PrivateMemorySize64 / 1MB), $app.HandleCount, $app.CPU
}
finally { & "$dir/GigaSaver.exe" --exit; Start-Sleep 2; Set-Brightness $start }
