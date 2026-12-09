; Inno Setup 6 script for goxlr-bridge. Build with installer\build.ps1 (passes AppVersion and the paths).
; Per-user install, no admin rights. Config, backups and logs live next to the exe and are never removed.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Root
  #define Root ".."
#endif
#ifndef ExeDir
  #define ExeDir Root + "\target\release"
#endif

#define AppName "GoXLR Bridge"
#define ExeName "goxlr-bridge.exe"
#define PluginName "com.goxlr-bridge.streamdeck.streamDeckPlugin"
; same value name as src\autostart.rs, so the web UI's autostart switch sees the entry
#define RunValue "goxlr-bridge"

[Setup]
AppId={{6F1E3C52-8B0A-4C55-9D7E-2B5A0C9E4F11}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=goxlr-bridge
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
DisableWelcomePage=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=Output
OutputBaseFilename=GoXLR-Bridge-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#ExeName}
UninstallDisplayName={#AppName}
LicenseFile={#Root}\LICENSE
; the running bridge is stopped in PrepareToInstall, not via the Restart Manager
CloseApplications=no

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
de.Autostart=Beim Anmelden automatisch starten
en.Autostart=Start automatically at sign-in
de.OpenUi=Weboberfläche öffnen
en.OpenUi=Open web interface
de.StartNow=GoXLR Bridge jetzt starten
en.StartNow=Start GoXLR Bridge now
de.Requirements=Voraussetzungen: GoXLR mit dem TC-Helicon-Treiber und Elgato Wave Link 3. Die GoXLR App und das GoXLR Utility dürfen nicht gleichzeitig laufen.
en.Requirements=Requirements: GoXLR with the TC-Helicon driver and Elgato Wave Link 3. The GoXLR App and the GoXLR Utility must not run at the same time.
de.StopFailed=Die laufende GoXLR Bridge ließ sich nicht beenden. Bitte über das Tray-Icon beenden und Setup erneut starten.
en.StopFailed=The running GoXLR Bridge could not be stopped. Please quit it from the tray icon and run setup again.

[Tasks]
Name: "autostart"; Description: "{cm:Autostart}"

[Files]
Source: "{#ExeDir}\{#ExeName}"; DestDir: "{app}"; Flags: ignoreversion
; the web UI's Stream Deck page offers this file for download (src\api.rs, plugin_path)
Source: "{#Root}\streamdeck\dist\{#PluginName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Root}\THIRD_PARTY.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#ExeName}"; Parameters: "run"; WorkingDir: "{app}"
Name: "{autoprograms}\{#AppName} - {cm:OpenUi}"; Filename: "http://127.0.0.1:47800/"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#RunValue}"; ValueData: """{app}\{#ExeName}"" run"; Tasks: autostart

[Run]
Filename: "{app}\{#ExeName}"; Parameters: "run"; WorkingDir: "{app}"; Description: "{cm:StartNow}"; Flags: nowait postinstall skipifsilent

[Code]
const
  WM_COMMAND = $0111;
  ID_QUIT = 2; // src\tray.rs: the tray menu's "Beenden" (undoes the monitoring mode, then exits)

function BridgeWindow(): HWND;
begin
  Result := FindWindowByClassName('GoxlrBridgeTray');
end;

// Quits a running bridge the same way as its tray menu; taskkill only if that does not work.
function StopBridge(): Boolean;
var
  I, Code: Integer;
begin
  if BridgeWindow() <> 0 then
  begin
    PostMessage(BridgeWindow(), WM_COMMAND, ID_QUIT, 0);
    for I := 1 to 50 do
    begin
      if BridgeWindow() = 0 then Break;
      Sleep(100);
    end;
    Sleep(500); // the process exits shortly after its window
  end;
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#ExeName}', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(300);
  Result := BridgeWindow() = 0;
end;

procedure InitializeWizard();
begin
  WizardForm.WelcomeLabel2.Caption := WizardForm.WelcomeLabel2.Caption + #13#10#13#10 + CustomMessage('Requirements');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not StopBridge() then
    Result := CustomMessage('StopFailed');
end;

function InitializeUninstall(): Boolean;
begin
  Result := StopBridge();
  if not Result then
    MsgBox(CustomMessage('StopFailed'), mbError, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  // remove the autostart entry only if it points to this installation (not to a copy built elsewhere)
  if CurUninstallStep = usPostUninstall then
    if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#RunValue}', Value) then
      if Pos(Lowercase(ExpandConstant('{app}\{#ExeName}')), Lowercase(Value)) > 0 then
        RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#RunValue}');
end;
