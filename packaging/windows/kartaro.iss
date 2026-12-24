; The Windows installer (T-22), for Inno Setup 6. `release.yml` compiles it:
;   ISCC /DVersion=<version> /DSource=<folder of the archive> /DOutput=<folder> kartaro.iss
; It installs for one user, so it does not ask for an administrator.

[Setup]
; Do not change AppId: an update finds the installed version with it.
AppId={{7C0B6E52-3F0D-4B57-9A5E-2D8A4C1F6E93}
AppName=Kartaro
AppVersion={#Version}
AppPublisher=Kartaro contributors
AppPublisherURL=https://github.com/toninho09/kartaro
DefaultDirName={localappdata}\Programs\Kartaro
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
SetupIconFile=kartaro.ico
UninstallDisplayIcon={app}\kartaro.ico
WizardStyle=modern
OutputDir={#Output}
OutputBaseFilename=kartaro-{#Version}-x86_64-setup

[Tasks]
Name: path; Description: "Add Kartaro to PATH, to use the command ""kartaro"" in a terminal"
Name: desktop; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion
Source: "kartaro.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Kartaro"; Filename: "{app}\kartaro.exe"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\kartaro.ico"
Name: "{autodesktop}\Kartaro"; Filename: "{app}\kartaro.exe"; WorkingDir: "{%USERPROFILE}"; IconFilename: "{app}\kartaro.ico"; Tasks: desktop

[Run]
Filename: "{app}\kartaro.exe"; WorkingDir: "{%USERPROFILE}"; Description: "Open Kartaro"; Flags: nowait postinstall skipifsilent

[Code]
{ The PATH of the user without the folder of Kartaro. The other folders do not change. }
function PathWithout(Path, Folder: String): String;
var
  Item: String;
  Split: Integer;
begin
  Result := '';
  while Path <> '' do
  begin
    Split := Pos(';', Path);
    if Split = 0 then
      Split := Length(Path) + 1;
    Item := Copy(Path, 1, Split - 1);
    Delete(Path, 1, Split);
    if (Item <> '') and (CompareText(RemoveBackslash(Item), Folder) <> 0) then
    begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Item;
    end;
  end;
end;

procedure SetPath(Add: Boolean);
var
  Old, New, Folder: String;
begin
  Folder := ExpandConstant('{app}');
  { A read error must not replace the PATH of the user. }
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Old) then
  begin
    if RegValueExists(HKCU, 'Environment', 'Path') then
      exit;
    Old := '';
  end;
  New := PathWithout(Old, Folder);
  { With no change to do, the PATH stays as the user wrote it. }
  if Add = (Pos(';' + Lowercase(Folder) + ';', ';' + Lowercase(Old) + ';') > 0) then
    exit;
  if Add then
  begin
    if New <> '' then
      New := New + ';';
    New := New + Folder;
  end;
  if New <> Old then
    RegWriteExpandStringValue(HKCU, 'Environment', 'Path', New);
end;

procedure CurStepChanged(Step: TSetupStep);
begin
  if Step = ssPostInstall then
    SetPath(WizardIsTaskSelected('path'));
end;

{ Windows does not let a program write to the file of a program that runs. }
function IsRunning(): Boolean;
var
  Exe: String;
begin
  Result := False;
  Exe := ExpandConstant('{app}\kartaro.exe');
  if FileExists(Exe) then
    try
      TFileStream.Create(Exe, fmOpenReadWrite or fmShareDenyNone).Free;
    except
      Result := True;
    end;
end;

{ Without this question, the uninstaller removes all but the open program. }
function InitializeUninstall(): Boolean;
begin
  Result := True;
  while Result and IsRunning() do
    Result := SuppressibleMsgBox('Kartaro is open, or an agent uses it. Quit Kartaro from its tray icon and stop '
      + 'the agents, then click Retry.', mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usUninstall then
    SetPath(False);
end;
