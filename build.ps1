param(
    [ValidateSet("test", "check", "debug", "release", "package")]
    [string]$Mode = "release",
    [string]$Version = "v1.0.1"
)

$ErrorActionPreference = "Stop"
$ProjectDir = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $ProjectDir

switch ($Mode) {
    "test" {
        cargo test --workspace --no-fail-fast
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        cargo test --manifest-path "crates\dynamic-island\Cargo.toml" --no-fail-fast
    }
    "check"   { cargo check --workspace }
    "debug"   { cargo build --bins }
    "release" { cargo build --release --bins }
    "package" { cargo build --release --bins }
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

function Copy-WebView2Loader($ProfileDir) {
    $dll = Get-ChildItem "$ProfileDir\build\webview2-com-sys\*\out\x64\WebView2Loader.dll" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($dll) {
        Copy-Item $dll.FullName (Join-Path $ProfileDir "WebView2Loader.dll") -Force
        return $dll.FullName
    }
    return $null
}

if ($Mode -eq "debug") {
    $copied = Copy-WebView2Loader (Join-Path $ProjectDir "target\debug")
    Write-Output "Debug build ready: target\debug\glassdock.exe (WebView2Loader: $copied)"
}
elseif ($Mode -eq "release" -or $Mode -eq "package") {
    $relDir = Join-Path $ProjectDir "target\release"
    $copied = Copy-WebView2Loader $relDir
    $distDir = Join-Path $ProjectDir "dist"
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
    $wvDll = if ($copied) { $copied } elseif (Test-Path (Join-Path $distDir "WebView2Loader.dll")) { Join-Path $distDir "WebView2Loader.dll" } else { $null }

    try {
        Copy-Item (Join-Path $relDir "GlassDockCorners.exe") (Join-Path $distDir "GlassDockCorners.exe") -Force
        Copy-Item (Join-Path $relDir "glassdock.exe") (Join-Path $distDir "GlassDock.exe") -Force
        if ($copied) {
            Copy-Item $copied (Join-Path $distDir "WebView2Loader.dll") -Force
        }
        Write-Output "Release package ready in: $distDir"
    } catch {
        Write-Output "Note: dist\ binaries are currently running; packaging directly from target\release\."
    }

    if ($Mode -eq "package") {
        $outDir = Join-Path $ProjectDir "release"
        $stageDir = Join-Path $outDir "GlassDock-$Version-win64"
        $zipPath = Join-Path $outDir "GlassDock-$Version-win64.zip"
        $shaPath = Join-Path $outDir "SHA256SUMS.txt"

        if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
        if (Test-Path $zipPath)  { Remove-Item $zipPath -Force }
        New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

        Copy-Item (Join-Path $relDir "glassdock.exe")        (Join-Path $stageDir "GlassDock.exe") -Force
        Copy-Item (Join-Path $relDir "GlassDockCorners.exe") (Join-Path $stageDir "GlassDockCorners.exe") -Force
        if (-not $wvDll) { throw "WebView2Loader.dll not found!" }
        Copy-Item $wvDll                                     (Join-Path $stageDir "WebView2Loader.dll") -Force
        Copy-Item (Join-Path $ProjectDir "README.md")         $stageDir -Force
        Copy-Item (Join-Path $ProjectDir "LICENSE")           $stageDir -Force
        Copy-Item (Join-Path $ProjectDir "NOTICE")            $stageDir -Force

        # Normalize timestamps to valid DOS ZIP range (1980..2107) so Compress-Archive never fails on pre-1980 DLLs
        $now = Get-Date
        Get-ChildItem -Path $stageDir -File | ForEach-Object { $_.LastWriteTime = $now }

        Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -CompressionLevel Optimal
        Remove-Item $stageDir -Recurse -Force

        $hash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  GlassDock-$Version-win64.zip" | Set-Content -Path $shaPath -Encoding Ascii

        $sizeMb = [math]::Round((Get-Item $zipPath).Length / 1MB, 2)
        Write-Output "Portable ZIP ready: $zipPath ($sizeMb MB)"
        Write-Output "SHA256: $hash"
    }
}
