param(
    [Parameter(Mandatory = $true)]
    [string]$Installer
)

# Verifie l'installation silencieuse, les raccourcis, l'autostart puis la
# desinstallation complete de l'installeur Inno.
$ErrorActionPreference = "Stop"

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw $Message
    }
}

function Test-RunValue {
    $key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    $value = (Get-ItemProperty -Path $key -Name "CheckMate" -ErrorAction SilentlyContinue).CheckMate
    return $value
}

$Installer = (Resolve-Path $Installer).Path
$AppDir = Join-Path $env:LOCALAPPDATA "Programs\CheckMate"
$Shortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\CheckMate.lnk"

# Simule les restes d'une installation PyInstaller 0.7.x pour verifier que la
# mise a jour les nettoie au lieu de laisser l'ancien bundle a cote du nouveau.
New-Item -ItemType Directory -Force (Join-Path $AppDir "_internal") | Out-Null
Set-Content (Join-Path $AppDir "_internal\old.dll") "legacy"

Write-Host "Installation silencieuse : $Installer" -ForegroundColor Cyan
$install = Start-Process -FilePath $Installer `
    -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-" `
    -Wait -PassThru
Assert-True ($install.ExitCode -eq 0) "installation echouee ($($install.ExitCode))"

foreach ($name in @(
    "checkmate.exe",
    "checkmate-watcher.exe",
    "checkmate-ui.exe",
    "checkmate.ico",
    "LICENSE",
    "Geist-OFL.txt",
    "GeistMono-OFL.txt",
    "README.md",
    "config.example.toml"
)) {
    Assert-True (Test-Path (Join-Path $AppDir $name)) "fichier absent apres installation : $name"
}
Assert-True (Test-Path (Join-Path $AppDir "unins000.exe")) "desinstalleur absent"
Assert-True (Test-Path $Shortcut) "raccourci menu demarrer absent"
Assert-True (-not (Test-Path (Join-Path $AppDir "_internal"))) "ancien bundle PyInstaller encore present"
$python = Get-ChildItem $AppDir -Recurse -Filter "*.py" -File
Assert-True (-not $python) "fichier Python installe"

$command = Test-RunValue
Assert-True ($command -ne $null) "valeur Run absente"
Assert-True ($command -like "*checkmate-watcher.exe*") "l'autostart ne pointe pas vers checkmate-watcher.exe"
Assert-True ($command -like "* run*") "l'autostart n'execute pas la boucle run"

$version = & (Join-Path $AppDir "checkmate.exe") --version
Assert-True ($LASTEXITCODE -eq 0) "checkmate.exe installe ne s'execute pas"
Write-Host "  $version"
$watcher = & (Join-Path $AppDir "checkmate-watcher.exe") --version
Assert-True ($LASTEXITCODE -eq 0) "checkmate-watcher.exe installe ne s'execute pas"
Write-Host "  $watcher"

Write-Host "Desinstallation silencieuse" -ForegroundColor Cyan
$uninstall = Start-Process -FilePath (Join-Path $AppDir "unins000.exe") `
    -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" `
    -Wait -PassThru
Assert-True ($uninstall.ExitCode -eq 0) "desinstallation echouee ($($uninstall.ExitCode))"

for ($i = 0; $i -lt 30; $i++) {
    if (-not (Test-Path (Join-Path $AppDir "checkmate.exe"))) {
        break
    }
    Start-Sleep -Seconds 1
}
Assert-True (-not (Test-Path (Join-Path $AppDir "checkmate.exe"))) "checkmate.exe encore present"
Assert-True (-not (Test-Path (Join-Path $AppDir "checkmate-watcher.exe"))) "checkmate-watcher.exe encore present"
Assert-True (-not (Test-Path (Join-Path $AppDir "checkmate-ui.exe"))) "checkmate-ui.exe encore present"
Assert-True (-not (Test-Path $Shortcut)) "raccourci encore present"
Assert-True ((Test-RunValue) -eq $null) "valeur Run encore presente"
Assert-True (-not (Get-Process -Name "checkmate", "checkmate-watcher", "checkmate-ui" -ErrorAction SilentlyContinue)) `
    "un processus CheckMate tourne encore"

Write-Host "Installeur valide : installation, raccourcis, autostart et desinstallation" -ForegroundColor Green
