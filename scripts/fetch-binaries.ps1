# Fetches the shared engine + tool binaries (and the LiteRT runtime DLLs the
# daemon imports) from the sibling Kitty checkout into src-tauri/binaries.
# Run once after a fresh clone, and again after updating Kitty.
#
# The binaries are NOT committed (they are ~230 MB); Kitty ships them via Git
# LFS. If Kitty's copies are missing, build them there first:
#   python plugins/build.py   (in the Kitty repo)

$ErrorActionPreference = "Stop"
$bacon = Split-Path -Parent $PSScriptRoot
$kitty = Join-Path (Split-Path -Parent $bacon) "Kitty"
$dest = Join-Path $bacon "src-tauri\binaries"

if (!(Test-Path $kitty)) {
    throw "Kitty checkout not found at $kitty - clone it beside Bacon first."
}
New-Item -ItemType Directory -Force -Path $dest | Out-Null

$files = @(
    @{ src = "src-tauri\binaries\bigtiny2-daemon-x86_64-pc-windows-msvc.exe"; required = $true },
    @{ src = "src-tauri\binaries\kitty-tools-x86_64-pc-windows-msvc.exe"; required = $true },
    @{ src = "src-tauri\binaries\kitty-web-x86_64-pc-windows-msvc.exe"; required = $true },
    @{ src = "src-tauri\resources\libLiteRt.dll"; required = $true },
    @{ src = "src-tauri\resources\libLiteRtWebGpuAccelerator.dll"; required = $true },
    @{ src = "src-tauri\resources\libLiteRtTopKWebGpuSampler.dll"; required = $true },
    @{ src = "src-tauri\resources\libwebgpu_dawn.dll"; required = $true },
    @{ src = "src-tauri\resources\libGemmaModelConstraintProvider.dll"; required = $true },
    @{ src = "src-tauri\resources\litert-lm.dll"; required = $true },
    @{ src = "src-tauri\resources\litert-lm-embed.dll"; required = $true }
)

foreach ($f in $files) {
    $src = Join-Path $kitty $f.src
    if (!(Test-Path $src)) {
        if ($f.required) { throw "Missing $src - run 'python plugins/build.py' in the Kitty repo." }
        continue
    }
    Copy-Item $src $dest -Force
    Write-Output "copied $($f.src)"
}
Write-Output "done: $dest"
