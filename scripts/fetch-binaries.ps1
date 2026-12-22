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

# Kitty 1.3.0 dropped the old summarizer runtime (litert-lm.dll,
# libGemmaModelConstraintProvider.dll); the engine imports neither. Bacon runs
# no local summarizer, so it does not need the DirectX DLLs Kitty adds for one.
$files = @(
    @{ src = "src-tauri\binaries\bigtiny2-daemon-x86_64-pc-windows-msvc.exe"; required = $true },
    @{ src = "src-tauri\binaries\kitty-tools-x86_64-pc-windows-msvc.exe"; required = $true },
    @{ src = "src-tauri\binaries\kitty-web-x86_64-pc-windows-msvc.exe"; required = $true },
    @{ src = "src-tauri\resources\libLiteRt.dll"; required = $true },
    @{ src = "src-tauri\resources\libLiteRtWebGpuAccelerator.dll"; required = $true },
    @{ src = "src-tauri\resources\libLiteRtTopKWebGpuSampler.dll"; required = $true },
    @{ src = "src-tauri\resources\libwebgpu_dawn.dll"; required = $true },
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

$baconMcpTarget = Join-Path $bacon "crates\bacon-mcp\target\bundle"
$baconMcpExe = Join-Path $baconMcpTarget "release\bacon-mcp.exe"
# Always built: cargo does nothing when it is current, and an exe left from an
# earlier release would otherwise ship again without its later fixes. It has a
# target folder of its own because an assistant may be running the exe in
# target\release, which cannot be replaced while it runs.
cargo build --release --target-dir $baconMcpTarget --manifest-path (Join-Path $bacon "crates\bacon-mcp\Cargo.toml")
if ($LASTEXITCODE -ne 0) { throw "Failed to build crates/bacon-mcp" }
Copy-Item $baconMcpExe (Join-Path $dest "bacon-mcp-x86_64-pc-windows-msvc.exe") -Force
Write-Output "copied bacon-mcp-x86_64-pc-windows-msvc.exe"
Write-Output "done: $dest"
