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
cargo build --manifest-path (Join-Path $Repo "rust\Cargo.toml") --release -p checkmate-cli --bin checkmate --bin checkmate-ui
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
    @(Join-Path $release "checkmate.exe", "checkmate.exe"),
    @(Join-Path $release "checkmate-ui.exe", "checkmate-ui.exe"),
    @(Join-Path $Root "assets\checkmate.ico", "checkmate.ico"),
    @(Join-Path $Root "LICENSE", "LICENSE"),
    @(Join-Path $Root "README.md", "README.md"),
    @(Join-Path $Root "config.example.toml", "config.example.toml")
)
foreach ($entry in $files) {
    $source = $entry[0]
    if (-not (Test-Path $source)) {
        throw "fichier absent : $source"
    }
    Copy-Item $source (Join-Path $stage $entry[1])
}

foreach ($name in @("checkmate.exe", "checkmate-ui.exe")) {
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
