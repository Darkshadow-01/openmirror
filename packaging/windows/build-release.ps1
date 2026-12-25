# Build a release-ready Windows MSI/NSIS installer with dynamically linked
# FFmpeg (vcpkg x64-windows) and the bundled signed release APK, then
# smoke-test the raw binary and the MSI-installed layout.
# Run on Windows with Node 20, Rust MSVC, and vcpkg (VCPKG_ROOT set).
$ErrorActionPreference = "Stop"

$root = Resolve-Path (Join-Path $PSScriptRoot "../..")
Set-Location $root

$apk = "crates/desktop/release-resources/android/server-apk.apk"
if (!(Test-Path $apk) -or (Get-Item $apk).Length -eq 0) {
    throw "missing staged signed APK: $apk (run scripts/stage-release-resources.sh <apk>)"
}

if (!$env:VCPKG_ROOT) {
    $env:VCPKG_ROOT = if ($env:VCPKG_INSTALLATION_ROOT) { $env:VCPKG_INSTALLATION_ROOT } else { "C:\vcpkg" }
}
$vcpkgRoot = $env:VCPKG_ROOT
$vcpkg = Join-Path $vcpkgRoot "vcpkg.exe"
if (!(Test-Path $vcpkg)) { throw "vcpkg.exe not found under VCPKG_ROOT=$vcpkgRoot" }

$installedBin = Join-Path $vcpkgRoot "installed\x64-windows\bin"
$hasCodec = $false
if (Test-Path $installedBin) {
    $hasCodec = [bool](Get-ChildItem $installedBin -Filter "avcodec*.dll" -ErrorAction SilentlyContinue)
}
if (!$hasCodec) {
    & $vcpkg install "ffmpeg:x64-windows"
    if ($LASTEXITCODE -ne 0) { throw "vcpkg install ffmpeg:x64-windows failed" }
}
$ffmpegDlls = Get-ChildItem $installedBin -Filter "*.dll"
if (!($ffmpegDlls | Where-Object { $_.Name -like "avcodec*.dll" })) {
    throw "no avcodec DLL in $installedBin"
}

# Stage DLLs as Tauri resources (target = executable/resource root so Windows
# loader and resource_dir() both find them).
$stageDir = "crates/desktop/release-resources/windows"
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
Get-ChildItem $stageDir -Filter "*.dll" -ErrorAction SilentlyContinue | Remove-Item -Force
$resources = [ordered]@{}
$resources["release-resources/android/server-apk.apk"] = "android/server-apk.apk"
foreach ($dll in $ffmpegDlls) {
    Copy-Item $dll.FullName (Join-Path $stageDir $dll.Name) -Force
    $resources["release-resources/windows/$($dll.Name)"] = $dll.Name
}
$configPath = Join-Path $root "crates/desktop/release-resources/tauri.release.windows.json"
$config = @{ bundle = @{ resources = $resources } }
[System.IO.File]::WriteAllText($configPath, ($config | ConvertTo-Json -Depth 10))

$env:VCPKGRS_DYNAMIC = "1"
Remove-Item Env:FFMPEG_DIR -ErrorAction SilentlyContinue
# The MSVC linker's default 1 MiB main-thread stack overflows bindgen while
# ffmpeg-sys-next parses the vcpkg FFmpeg headers; widen it for build scripts.
$env:RUSTFLAGS = ("$env:RUSTFLAGS -C link-arg=/STACK:33554432").Trim()

Push-Location "crates/desktop"
try {
    & npm ci
    if ($LASTEXITCODE -ne 0) { throw "npm ci failed" }
    & npm run tauri build -- --features "gpu,ffmpeg" --config $configPath --bundles "msi,nsis"
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
} finally {
    Pop-Location
}

# Raw release binary + resources copied beside it by tauri-build.
function Invoke-ReleaseSmoke {
    param([string]$Exe, [string]$ResourceDir, [string]$Label)
    $out = [System.IO.Path]::GetTempFileName()
    $err = [System.IO.Path]::GetTempFileName()
    try {
        # The release binary is GUI-subsystem: Start-Process -Wait is needed
        # for PowerShell to wait and expose ExitCode reliably.
        $proc = Start-Process -FilePath $Exe -ArgumentList "--release-smoke `"$ResourceDir`"" `
            -Wait -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
        if (Test-Path $out) { Get-Content $out | ForEach-Object { Write-Host $_ } }
        if (Test-Path $err) { Get-Content $err | ForEach-Object { Write-Host $_ } }
        if ($proc.ExitCode -ne 0) {
            throw "release smoke failed on $Label (exit $($proc.ExitCode))"
        }
    } finally {
        Remove-Item $out, $err -ErrorAction SilentlyContinue
    }
}

$exe = Join-Path $root "target\release\openmirror-desktop.exe"
Invoke-ReleaseSmoke $exe (Join-Path $root "target\release") "target/release binary"

$msi = Get-ChildItem (Join-Path $root "target\release\bundle\msi") -Filter "*.msi" -ErrorAction Stop | Select-Object -First 1
$nsis = Get-ChildItem (Join-Path $root "target\release\bundle\nsis") -Filter "*.exe" -ErrorAction Stop | Select-Object -First 1
if (!(Test-Path $msi.FullName)) { throw "no MSI produced" }
if (!(Test-Path $nsis.FullName)) { throw "no NSIS installer produced" }

# Administrative MSI extraction mirrors the installed layout: bundled DLLs
# beside the exe, APK under android/.
$extract = Join-Path ([System.IO.Path]::GetTempPath()) ("openmirror-msi-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force -Path $extract | Out-Null
try {
    $proc = Start-Process msiexec.exe -ArgumentList "/a `"$($msi.FullName)`" /qn TARGETDIR=`"$extract`"" -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "msiexec /a failed with exit code $($proc.ExitCode)" }
    $installedExe = Get-ChildItem $extract -Recurse -Filter "openmirror-desktop.exe" | Select-Object -First 1
    if (!$installedExe) { throw "openmirror-desktop.exe missing from extracted MSI" }
    $installedDir = $installedExe.DirectoryName
    if (!(Test-Path (Join-Path $installedDir "android\server-apk.apk"))) {
        throw "bundled APK missing from extracted MSI layout: $installedDir\android\server-apk.apk"
    }
    Invoke-ReleaseSmoke $installedExe.FullName $installedDir "MSI-installed layout"
} finally {
    Remove-Item -Recurse -Force $extract -ErrorAction SilentlyContinue
}

# Silent NSIS install into a temp directory and smoke the installed layout.
$nsisRoot = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
if ($nsisRoot -match '\s') { $nsisRoot = "$($env:SystemDrive)\" }
$nsisDir = Join-Path $nsisRoot ("openmirror-nsis-" + [guid]::NewGuid())
try {
    $proc = Start-Process -FilePath $nsis.FullName -ArgumentList "/S /D=$nsisDir" -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "NSIS silent install failed with exit code $($proc.ExitCode)" }
    $installedExe = Get-ChildItem $nsisDir -Recurse -Filter "openmirror-desktop.exe" | Select-Object -First 1
    if (!$installedExe) { throw "openmirror-desktop.exe missing from NSIS install dir" }
    $installedDir = $installedExe.DirectoryName
    if (!(Test-Path (Join-Path $installedDir "android\server-apk.apk"))) {
        throw "bundled APK missing from NSIS layout: $installedDir\android\server-apk.apk"
    }
    Invoke-ReleaseSmoke $installedExe.FullName $installedDir "NSIS-installed layout"
} finally {
    Remove-Item -Recurse -Force $nsisDir -ErrorAction SilentlyContinue
}

New-Item -ItemType Directory -Force -Path (Join-Path $root "dist") | Out-Null
Copy-Item $msi.FullName (Join-Path $root "dist")
Copy-Item $nsis.FullName (Join-Path $root "dist")
Write-Host "Windows release installers + smoke passed"
