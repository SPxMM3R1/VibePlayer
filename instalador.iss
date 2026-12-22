; Instalador de VibePlayer (Inno Setup 6). Se compila en GitHub Actions después de empaquetar.ps1:
;   ISCC /DVersion=0.0.4 instalador.iss
; Se instala solo para el usuario actual y no pide permisos de administrador.
#ifndef Version
  #error Falta /DVersion=x.y.z
#endif

[Setup]
AppId={{6B0B7C0E-6F0B-4C39-9C0B-5E1D2A7F4C11}
AppName=VibePlayer
AppVersion={#Version}
AppVerName=VibePlayer {#Version}
AppPublisher=VibePlayer
AppPublisherURL=https://github.com/SPxMM3R1/VibePlayer
VersionInfoVersion={#Version}
DefaultDirName={autopf}\VibePlayer
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=.
OutputBaseFilename=VibePlayer-instalador
SetupIconFile=recursos\VibePlayer.ico
UninstallDisplayIcon={app}\VibePlayer.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic
ChangesAssociations=yes
CloseApplications=no

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "escritorio"; Description: "Crear un acceso directo en el escritorio"; Flags: unchecked

[InstallDelete]
; Evita que queden fuentes o shaders de versiones anteriores.
Type: filesandordirs; Name: "{app}\fonts"
Type: filesandordirs; Name: "{app}\shaders"

[Files]
Source: "publicado\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\VibePlayer"; Filename: "{app}\VibePlayer.exe"
Name: "{autodesktop}\VibePlayer"; Filename: "{app}\VibePlayer.exe"; Tasks: escritorio

[Registry]
; Aparece en "Abrir con" y en Aplicaciones predeterminadas, sin cambiar el reproductor que uses hoy.
Root: HKCU; Subkey: "Software\Classes\VibePlayer.Archivo"; ValueType: string; ValueData: "Video o audio"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\VibePlayer.Archivo\DefaultIcon"; ValueType: string; ValueData: "{app}\VibePlayer.exe,0"
Root: HKCU; Subkey: "Software\Classes\VibePlayer.Archivo\shell\open\command"; ValueType: string; ValueData: """{app}\VibePlayer.exe"" ""%1"""
Root: HKCU; Subkey: "Software\VibePlayer"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "VibePlayer"
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Reproductor de video minimalista"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "VibePlayer"; ValueData: "Software\VibePlayer\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mkv\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mkv"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.mp4\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp4"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.m4v\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4v"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.avi\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".avi"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.mov\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mov"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.wmv\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wmv"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.webm\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".webm"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.ts\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ts"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.m2ts\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m2ts"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.mts\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mts"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.mpg\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpg"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.mpeg\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpeg"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.flv\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".flv"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.ogv\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ogv"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.vob\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".vob"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.3gp\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".3gp"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.divx\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".divx"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.mp3\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp3"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.flac\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".flac"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.m4a\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4a"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.ogg\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ogg"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.opus\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".opus"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.wav\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wav"; ValueData: "VibePlayer.Archivo"
Root: HKCU; Subkey: "Software\Classes\.aac\OpenWithProgids"; ValueType: string; ValueName: "VibePlayer.Archivo"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\VibePlayer\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aac"; ValueData: "VibePlayer.Archivo"

[Run]
Filename: "{app}\VibePlayer.exe"; Description: "Abrir VibePlayer"; Flags: nowait postinstall skipifsilent
Filename: "{app}\VibePlayer.exe"; Flags: nowait; Check: Reiniciar

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\VibePlayer\actualizaciones"
Type: dirifempty; Name: "{localappdata}\VibePlayer"

[Code]
function Reiniciar: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:REINICIAR|0}') = '1');
end;

// Al actualizar, la app lanza el instalador justo antes de cerrarse: hay que esperarla.
// Si otra ventana de VibePlayer sigue abierta, no se toca nada y se reintenta en el próximo cierre.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var I: Integer;
begin
  Result := '';
  I := 0;
  while CheckForMutexes('VibePlayer.EnUso') and (I < 100) do begin
    if not WizardSilent then I := I + 4;
    I := I + 1;
    Sleep(200);
  end;
  if CheckForMutexes('VibePlayer.EnUso') then
    Result := 'VibePlayer está abierto. Ciérralo y vuelve a intentarlo.'
  else
    CreateMutex('VibePlayer.Instalando');
end;

function InitializeUninstall: Boolean;
begin
  Result := not CheckForMutexes('VibePlayer.EnUso');
  if not Result and not UninstallSilent then
    MsgBox('VibePlayer está abierto. Ciérralo y vuelve a intentarlo.', mbError, MB_OK);
end;

// Los formatos que se asociaron desde Configuración vuelven a la app que tenían.
procedure CurUninstallStepChanged(Paso: TUninstallStep);
var Tipos: TArrayOfString; I: Integer; Actual, Antes: String;
begin
  if Paso <> usUninstall then Exit;
  if RegGetValueNames(HKCU, 'Software\VibePlayer\Anterior', Tipos) then
    for I := 0 to GetArrayLength(Tipos) - 1 do
      if RegQueryStringValue(HKCU, 'Software\Classes\' + Tipos[I], '', Actual) and (Actual = 'VibePlayer.Archivo') then
        if RegQueryStringValue(HKCU, 'Software\VibePlayer\Anterior', Tipos[I], Antes) and (Antes <> '') then
          RegWriteStringValue(HKCU, 'Software\Classes\' + Tipos[I], '', Antes)
        else
          RegDeleteValue(HKCU, 'Software\Classes\' + Tipos[I], '');
end;
