# Builds GigaSaver and embeds its icon and manifest.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$cargo = (Get-Command cargo -ErrorAction SilentlyContinue)?.Source ?? "$env:USERPROFILE\.cargo\bin\cargo.exe"
& $cargo build --release
if ($LASTEXITCODE) { throw 'Build failed.' }
$out = Join-Path $PSScriptRoot 'GigaSaver.exe'
$tmp = Join-Path $PSScriptRoot 'target\GigaSaver.patched.exe'
Copy-Item target\release\GigaSaver.exe $tmp -Force

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Giga -Name Res -MemberDefinition @'
[DllImport("kernel32", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr BeginUpdateResourceW(string f, bool del);
[DllImport("kernel32", SetLastError=true)] public static extern bool UpdateResourceW(IntPtr h, IntPtr type, IntPtr name, ushort lang, byte[] data, int size);
[DllImport("kernel32", SetLastError=true)] public static extern bool EndUpdateResourceW(IntPtr h, bool discard);
'@
function New-IconPng([int]$s) {
    $b = [Drawing.Bitmap]::new($s, $s); $g = [Drawing.Graphics]::FromImage($b)
    $g.Clear([Drawing.ColorTranslator]::FromHtml('#06282d'))
    $on = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml('#f2ff3d'))
    $off = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml('#2b7780'))
    $m = [Math]::Max(2, [int]($s / 8)); $gap = [Math]::Max(1, [int]($s / 16)); $w = [Math]::Floor(($s - 2 * $m - 3 * $gap) / 4)
    $x0 = [Math]::Floor(($s - 4 * $w - 3 * $gap) / 2)
    0..3 | ForEach-Object { $h = [int](($s - 2 * $m) * ($_ + 1) / 4); $g.FillRectangle(($_ -lt 3 ? $on : $off), [int]($x0 + $_ * ($w + $gap)), $s - $m - $h, [int]$w, $h) }
    $ms = [IO.MemoryStream]::new(); $b.Save($ms, [Drawing.Imaging.ImageFormat]::Png); $g.Dispose(); $b.Dispose()
    , $ms.ToArray()
}
$h = [Giga.Res]::BeginUpdateResourceW($tmp, $false)
if ($h -eq 0) { throw 'Could not open the executable.' }
$sizes = 16, 20, 24, 32, 48, 256
$grp = [IO.MemoryStream]::new(); $bw = [IO.BinaryWriter]::new($grp)
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$ok = $true; $id = 1
foreach ($s in $sizes) {
    $png = New-IconPng $s
    $ok = $ok -and [Giga.Res]::UpdateResourceW($h, 3, $id, 0, $png, $png.Length)
    $bw.Write([byte]($s % 256)); $bw.Write([byte]($s % 256)); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([uint16]1); $bw.Write([uint16]32); $bw.Write([uint32]$png.Length); $bw.Write([uint16]$id); $id++
}
$d = $grp.ToArray(); $ok = $ok -and [Giga.Res]::UpdateResourceW($h, 14, 1, 0, $d, $d.Length)
$man = [Text.Encoding]::UTF8.GetBytes('<?xml version="1.0" encoding="UTF-8" standalone="yes"?><assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="amd64" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency><trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo><compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility></assembly>')
$ok = $ok -and [Giga.Res]::UpdateResourceW($h, 24, 1, 0, $man, $man.Length)
if (-not ([Giga.Res]::EndUpdateResourceW($h, -not $ok) -and $ok)) { throw 'Could not write icon and manifest.' }
Move-Item $tmp $out -Force
"Done: $out ($([Math]::Round((Get-Item $out).Length / 1KB)) KB)"
