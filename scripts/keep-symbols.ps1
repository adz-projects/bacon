# Keep the symbols of a release build, so a crash dump from that exact build
# can be read later. Run it right after `pnpm tauri build`.
#
# Copies target/release/bacon.exe and bacon.pdb into
# symbols/<version>-<PE timestamp>/ (gitignored). The PE timestamp is what a
# crash report or dump names (e.g. 0x6b1b39b2), so the folder for a dump is
# easy to find. In WinDbg: .sympath srv*;<that folder>   then  .reload /f bacon.exe
#
# If symstore.exe (Debugging Tools for Windows) is on PATH, the files are also
# added to the symbol store at symbols/store, which WinDbg can use for every
# release at once: .sympath srv*;<repo>\symbols\store

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'src-tauri\target\release'
$exe = Join-Path $release 'bacon.exe'
$pdb = Join-Path $release 'bacon.pdb'

foreach ($f in @($exe, $pdb)) {
    if (-not (Test-Path $f)) { throw "Missing $f. Build a release first (pnpm tauri build)." }
}
if ((Get-Item $pdb).LastWriteTime -lt (Get-Item $exe).LastWriteTime.AddMinutes(-5)) {
    throw "bacon.pdb is older than bacon.exe: it is not from this build."
}

# The PE header's TimeDateStamp: offset 0x3C holds the PE header offset; the
# stamp sits 8 bytes into the PE header.
$bytes = [System.IO.File]::ReadAllBytes($exe)
$peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
$stamp = [BitConverter]::ToUInt32($bytes, $peOffset + 8)
$version = (Get-Item $exe).VersionInfo.ProductVersion
$name = '{0}-{1:x8}' -f $version, $stamp

$dest = Join-Path $root "symbols\$name"
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item $exe, $pdb $dest -Force
Write-Output "Kept bacon.exe + bacon.pdb in $dest"

$symstore = Get-Command symstore.exe -ErrorAction SilentlyContinue
if ($symstore) {
    $store = Join-Path $root 'symbols\store'
    & $symstore.Source add /f $dest /s $store /t Bacon /v $version | Out-Null
    Write-Output "Added to the symbol store at $store"
}
