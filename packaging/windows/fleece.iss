; Windows installer for Fleece (Inno Setup 6). Built by .github/workflows/release.yml:
;   iscc /DVersion=<x.y.z> /DSource=<folder with fleece.exe> packaging\windows\fleece.iss
; Installs for the current user (no admin prompt), with a Start menu entry.

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Source
  #define Source "..\..\target\release"
#endif

[Setup]
AppId={{8D3C2A41-9E5B-4C1F-A7D2-3F6B1E9C0A54}
AppName=Fleece
AppVersion={#Version}
AppVerName=Fleece {#Version}
AppPublisher=webhookstudios
AppPublisherURL=https://webhookstudioapps.netlify.app
AppSupportURL=https://github.com/webhookstudios/fleece/issues
DefaultDirName={autopf}\Fleece
DefaultGroupName=Fleece
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile=..\..\LICENSE
OutputDir=..\..\dist
OutputBaseFilename=Fleece-{#Version}-windows-x64-setup
SetupIconFile=..\icons\fleece.ico
UninstallDisplayIcon={app}\Fleece.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Files]
Source: "{#Source}\fleece.exe"; DestDir: "{app}"; DestName: "Fleece.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"

[Icons]
Name: "{autoprograms}\Fleece"; Filename: "{app}\Fleece.exe"
Name: "{autodesktop}\Fleece"; Filename: "{app}\Fleece.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Put Fleece on the desktop"; Flags: unchecked

[Run]
Filename: "{app}\Fleece.exe"; Description: "Open Fleece"; Flags: nowait postinstall skipifsilent
