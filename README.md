# VibePlayer

Reproductor de video minimalista para Windows, hecho con C#, WPF y [libmpv](https://mpv.io).

- El video ocupa la ventana y los controles aparecen solo al mover el cursor.
- Mica en las ventanas y acrílico sobre el video (Windows 11 22H2 o posterior).
- Decodificación por hardware, subtítulos, capítulos, capturas y lista de reproducción.

## Requisitos

Windows 10 u 11 de 64 bits y [.NET 8 Desktop Runtime](https://dotnet.microsoft.com/download/dotnet/8.0).

## Compilar

GitHub Actions compila cada cambio en `main`: el resultado queda en la pestaña **Actions**, como `VibePlayer-windows-x64`. Una etiqueta `v*` crea además una versión descargable.

En tu equipo, con el SDK de .NET 8, copia `libmpv-2.dll` en `app/native` (ver [LEEME](app/native/LEEME.md)) y ejecuta:

```powershell
dotnet build app -c Release
```

## Atajos

| Tecla | Acción |
|---|---|
| Espacio | Reproducir o pausar |
| ← → | Retroceder o adelantar |
| ↑ ↓ | Volumen |
| F, Entrar | Pantalla completa |
| Re Pág, Av Pág | Anterior o siguiente |
| . | Avanzar un fotograma |
| S, M, C, V, R | Detener, silenciar, capturar, subtítulos, rotar |
| I, L | Información, lista |
| Ctrl+O, Ctrl+S | Abrir, configuración |

## Componentes de terceros

- libmpv y FFmpeg, bajo LGPL. Se enlazan como DLL reemplazable; detalles y código fuente en [app/native](app/native/LEEME.md).
- Google Sans, Inter, Geist, Manrope, Figtree y DM Sans, bajo SIL Open Font License. Licencias en [app/fonts](app/fonts). Son versiones estáticas (Regular y SemiBold) generadas a partir de las variables de Google Fonts.
