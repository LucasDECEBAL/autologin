param(
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"
$Root = Resolve-Path (Join-Path $PSScriptRoot "..")
$Repo = Resolve-Path (Join-Path $Root "..")
Set-Location $Root

if (-not $Version) {
    $Version = (Get-Content (Join-Path $Repo "VERSION") -Raw).Trim()
}

Write-Host "Compilation des binaires Rust ($Version)" -ForegroundColor Cyan
cargo build --manifest-path (Join-Path $Repo "rust\Cargo.toml") --release -p checkmate-cli --bin checkmate --bin checkmate-ui --bin checkmate-watcher
if ($LASTEXITCODE -ne 0) {
    throw "compilation Rust echouee"
}

$release = Join-Path $Repo "rust\target\release"
$stage = Join-Path $Root "dist\CheckMate"
if (Test-Path $stage) {
    Remove-Item -Recurse -Force $stage
}
New-Item -ItemType Directory -Force $stage | Out-Null

$files = @(
    @{ Source = (Join-Path $release "checkmate.exe"); Dest = "checkmate.exe" },
    @{ Source = (Join-Path $release "checkmate-watcher.exe"); Dest = "checkmate-watcher.exe" },
    @{ Source = (Join-Path $release "checkmate-ui.exe"); Dest = "checkmate-ui.exe" },
    @{ Source = (Join-Path $Root "assets\checkmate.ico"); Dest = "checkmate.ico" },
    @{ Source = (Join-Path $Root "LICENSE"); Dest = "LICENSE" },
    @{
        Source = (Join-Path $Repo "rust\crates\checkmate-ui\assets\fonts\Geist-OFL.txt")
        Dest = "Geist-OFL.txt"
    },
    @{
        Source = (Join-Path $Repo "rust\crates\checkmate-ui\assets\fonts\GeistMono-OFL.txt")
        Dest = "GeistMono-OFL.txt"
    },
    @{ Source = (Join-Path $Root "README.md"); Dest = "README.md" },
    @{ Source = (Join-Path $Root "config.example.toml"); Dest = "config.example.toml" }
)
foreach ($entry in $files) {
    $source = $entry.Source
    if (-not (Test-Path $source)) {
        throw "fichier absent : $source"
    }
    Copy-Item $source (Join-Path $stage $entry.Dest)
}

$python = Get-ChildItem $stage -Recurse -Filter "*.py" -File
if ($python) {
    throw "un fichier Python reste dans le paquet : $($python[0].FullName)"
}

foreach ($name in @("checkmate.exe", "checkmate-watcher.exe", "checkmate-ui.exe")) {
    $output = & (Join-Path $stage $name) --version
    if ($LASTEXITCODE -ne 0) {
        throw "$name ne s'execute pas"
    }
    Write-Host "  $output"
}

$candidates = @(
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe"
)
$iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    throw "Inno Setup introuvable. Installe-le avec : choco install innosetup"
}

& $iscc "/DMyAppVersion=$Version" "packaging\checkmate.iss"
if ($LASTEXITCODE -ne 0) {
    throw "compilation de l'installeur echouee"
}
Write-Host "Installeur cree dans dist-installer" -ForegroundColor Green
