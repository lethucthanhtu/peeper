; Peeper installer (Inno Setup 6.5+ / 7). Build it with scripts\installer.ps1, which stages the
; files and passes the defines below. Do not compile this file by hand without them.
;
; Per-user install on purpose: the app keeps its data in <install dir>\data (CAMDECK_HOME aside),
; so the install dir must be writable without admin rights. The data folder is never part of the
; package, so upgrades leave it alone, and uninstall only removes it when the user says so.

#ifndef AppVersion
  #error AppVersion is not defined (run scripts\installer.ps1)
#endif
#ifndef StageDir
  #error StageDir is not defined (run scripts\installer.ps1)
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

#define AppName "Peeper"
#define AppExe "peeper.exe"

[Setup]
; Never change AppId: Windows uses it to find the installed copy for upgrades and uninstall.
AppId={{6F1C2B7E-4D3A-4E8B-9C61-2A5D7E0B9F14}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName}
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename={#AppName}-Setup-{#AppVersion}
SetupIconFile=..\assets\brand\peeper.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ShowLanguageDialog=auto
UsePreviousLanguage=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "vi"; MessagesFile: "Vietnamese.isl"

[CustomMessages]
en.DeleteDataPrompt=Also delete Peeper's data (settings, saved logins, snapshots and recordings) in:%n%1%n%nChoose No to keep it for a later reinstall.
vi.DeleteDataPrompt=Xoá luôn dữ liệu của Peeper (cài đặt, thông tin đăng nhập đã lưu, ảnh chụp và video ghi lại) trong:%n%1%n%nChọn Không để giữ lại cho lần cài sau.
en.LaunchApp=Launch Peeper
vi.LaunchApp=Mở Peeper

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; The exe was called camdeck.exe before the rename; drop it when installing over an old copy.
Type: files; Name: "{app}\camdeck.exe"

[Files]
; The stage dir holds exactly what ships: peeper.exe, the FFmpeg DLLs, bridges\ and the notices.
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
; AppUserModelID must match brand::APP_USER_MODEL_ID so toasts show Peeper's name and icon.
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Peeper"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "Peeper"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchApp}"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if CurUninstallStep <> usPostUninstall then
    Exit;
  DataDir := ExpandConstant('{app}\data');
  if not DirExists(DataDir) then
    Exit;
  // Silent uninstalls keep the data; only an explicit Yes deletes it.
  if UninstallSilent then
    Exit;
  if MsgBox(FmtMessage(CustomMessage('DeleteDataPrompt'), [DataDir]),
            mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    DelTree(DataDir, True, True, True);
end;
