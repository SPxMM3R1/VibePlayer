# Instala VibePlayer, lo abre, lo cierra y lo desinstala. Con -Actualizar comprueba además que se
# actualiza solo desde la última versión publicada. Pensado para GitHub Actions: modifica el equipo.
param([Parameter(Mandatory)][string]$Instalador, [switch]$Actualizar)
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "Esta prueba instala y desinstala VibePlayer; solo se ejecuta en GitHub Actions" }
$dir = "$env:LOCALAPPDATA\Programs\VibePlayer"
$exe = "$dir\VibePlayer.exe"
$desinstalar = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6B0B7C0E-6F0B-4C39-9C0B-5E1D2A7F4C11}_is1"

# Sin vídeo la ventana principal está oculta y solo se ve la barra; se busca por clase y se cierra por mensaje.
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class VibeVentana {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr wp, IntPtr lp);
    public static IntPtr FindByClass(string cls) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => { var c = new StringBuilder(128); GetClassName(h, c, 128); if (c.ToString() == cls) { found = h; return false; } return true; }, IntPtr.Zero);
        return found;
    }
    public static bool BarraVisible() {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            var t = new StringBuilder(128); GetWindowText(h, t, 128);
            if (t.ToString() != "Controles de VibePlayer") return true;
            var c = new StringBuilder(128); GetClassName(h, c, 128);
            if (c.ToString() == "VibePlayer") { found = h; return false; }
            return true;
        }, IntPtr.Zero);
        return found != IntPtr.Zero;
    }
    public static bool Cerrar() {
        IntPtr h = FindByClass("VibePlayer.Principal");
        return h != IntPtr.Zero && PostMessage(h, 0x0010, IntPtr.Zero, IntPtr.Zero);
    }
}
'@

function Comprobar($nombre, $valor) { if ($valor) { Write-Host "ok    $nombre" } else { throw "FALLA $nombre" } }
function Esperar($segundos, [scriptblock]$c) { for ($i = 0; $i -lt $segundos * 2; $i++) { if (& $c) { return $true }; Start-Sleep -Milliseconds 500 }; $false }
function Abrir {
  $p = Start-Process $exe -PassThru
  $null = $p.Handle
  Comprobar "se abre la barra" (Esperar 40 { $p.Refresh(); $p.HasExited -or [VibeVentana]::BarraVisible() })
  Comprobar "sigue abierta" (-not $p.HasExited)
  $p
}
function Cerrar($p) {
  if (-not [VibeVentana]::Cerrar()) { $null = $p.CloseMainWindow() }
  Comprobar "se cierra bien" ($p.WaitForExit(20000) -and $p.ExitCode -eq 0)
}

$p = Start-Process (Resolve-Path $Instalador) "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=instalar.log" -PassThru -Wait
if ($p.ExitCode) { Get-Content instalar.log -Tail 30 }
Comprobar "instala" ($p.ExitCode -eq 0)
foreach ($f in "VibePlayer.exe", "libmpv-2.dll", "fonts\GoogleSans-Regular.ttf", "shaders\detalle.glsl", "licencias-libmpv\LICENSE.LGPL", "unins000.exe") { Comprobar $f (Test-Path "$dir\$f") }
$v = (Get-ItemProperty $desinstalar).DisplayVersion
Comprobar "versión $v" ((Get-Item $exe).VersionInfo.FileVersion.StartsWith($v))
Comprobar "acceso en el menú Inicio" (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\VibePlayer.lnk")
Comprobar "aparece en Abrir con" ((Get-Item "HKCU:\Software\Classes\.mkv\OpenWithProgids").Property -contains "VibePlayer.Archivo")

$p = Abrir
Start-Sleep 4
Comprobar "el motor arranca" (-not $p.HasExited -and ($p.Modules.ModuleName -contains "libmpv-2.dll"))
$otro = Start-Process $exe -PassThru
$null = $otro.Handle
Comprobar "usa una sola ventana" ($otro.WaitForExit(15000) -and $otro.ExitCode -eq 0 -and @(Get-Process VibePlayer).Count -eq 1)
Cerrar $p

if ($Actualizar) {
  # Se hace pasar por una versión antigua; el archivo borrado vuelve solo si la actualización se instala.
  $env:VIBEPLAYER_VERSION = "0.0.0"
  Remove-Item "$dir\shaders\detalle.glsl"
  Remove-Item "$env:LOCALAPPDATA\VibePlayer\actualizaciones" -Recurse -ErrorAction SilentlyContinue
  $p = Abrir
  Comprobar "descarga la versión nueva" (Esperar 120 { Test-Path "$env:LOCALAPPDATA\VibePlayer\actualizaciones\VibePlayer-*.exe" })
  Start-Sleep 5
  Cerrar $p
  Remove-Item Env:VIBEPLAYER_VERSION
  Comprobar "se instala al cerrar" (Esperar 90 { Test-Path "$dir\shaders\detalle.glsl" })
  Comprobar "termina la instalación" (Esperar 60 { -not (Get-Process "VibePlayer-*" -ErrorAction SilentlyContinue) })
  $p = Abrir
  Cerrar $p
}

Start-Process "$dir\unins000.exe" "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART" -Wait
Comprobar "desinstala" (Esperar 30 { -not (Test-Path $exe) })
Comprobar "limpia el registro" (-not (Test-Path $desinstalar) -and -not (Test-Path "HKCU:\Software\Classes\VibePlayer.Archivo"))
