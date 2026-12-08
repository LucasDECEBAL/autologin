#define MyAppName "CheckMate"
#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

[Setup]
AppId={{8D2F5E1C-6B7A-4C3D-9E21-5A7B9C0D1E2F}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=CheckMate
DefaultDirName={localappdata}\Programs\CheckMate
DefaultGroupName=CheckMate
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist-installer
OutputBaseFilename=CheckMate-Setup-{#MyAppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\assets\checkmate.ico
SetupMutex=CheckMateSetupMutex
UninstallDisplayIcon={app}\checkmate.ico
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktopicon"; Description: "Creer un raccourci sur le Bureau"; GroupDescription: "Raccourcis"; Flags: unchecked
Name: "autostart"; Description: "Lancer CheckMate au demarrage de la session"; GroupDescription: "Demarrage"

[Files]
Source: "..\dist\CheckMate\checkmate.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\checkmate-watcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\checkmate-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\checkmate.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\Geist-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\GeistMono-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\CheckMate\config.example.toml"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Nettoyer les restes d'une installation PyInstaller 0.7.x lors d'une mise a jour.
Type: filesandordirs; Name: "{app}\_internal"
Type: files; Name: "{app}\CheckMate.exe"

[Icons]
Name: "{userprograms}\CheckMate"; Filename: "{app}\checkmate-ui.exe"; Comment: "Ouvrir CheckMate"; AppUserModelID: "fr.checkmate.CheckMate"; IconFilename: "{app}\checkmate.ico"
Name: "{userdesktop}\CheckMate"; Filename: "{app}\checkmate-ui.exe"; Tasks: desktopicon; AppUserModelID: "fr.checkmate.CheckMate"; IconFilename: "{app}\checkmate.ico"

[Run]
Filename: "{app}\checkmate-ui.exe"; Parameters: "autostart enable --executable ""{app}\checkmate-watcher.exe"" --config ""{localappdata}\checkmate-watcher\config.toml"""; Tasks: autostart; Flags: runhidden; StatusMsg: "Installation du demarrage automatique..."
Filename: "{app}\checkmate-ui.exe"; Parameters: "--setup"; Description: "Configurer CheckMate"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM checkmate.exe"; Flags: runhidden; RunOnceId: "KillEngine"
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM checkmate-ui.exe"; Flags: runhidden; RunOnceId: "KillUi"
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /F /TN CheckMate"; Flags: runhidden; RunOnceId: "DeleteOldTask"
Filename: "{sys}\reg.exe"; Parameters: "delete ""HKCU\Software\Microsoft\Windows\CurrentVersion\Run"" /v CheckMate /f"; Flags: runhidden; RunOnceId: "DeleteRunKey"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RunValue = 'CheckMate';

procedure KillRunningApp;
var
  ResultCode: Integer;
begin
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/F /IM checkmate.exe',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/F /IM checkmate-watcher.exe',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/F /IM checkmate-ui.exe',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
end;

procedure RelaunchApp;
var
  Command: String;
  ResultCode: Integer;
begin
  { La cle Run contient la commande exacte du demarrage automatique, donc un
    eventuel --config personnalise est respecte. Absente, l'autostart est
    desactive : on ne relance rien. }
  if not RegQueryStringValue(HKCU, RunKey, RunValue, Command) then
    Exit;
  Exec(
    ExpandConstant('{cmd}'),
    '/C start "" ' + Command,
    ExpandConstant('{app}'),
    SW_HIDE,
    ewNoWait,
    ResultCode
  );
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
    KillRunningApp;
  { Mise a jour silencieuse uniquement : une installation interactive ouvre
    deja l'assistant de configuration. La relance attend ssDone pour que la
    section [Run] ait reecrit la cle d'autostart, y compris lors d'une mise a
    jour depuis une installation 0.7.x qui l'avait supprimee. }
  if (CurStep = ssDone) and WizardSilent then
    RelaunchApp;
end;
