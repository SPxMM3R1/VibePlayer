# VibePlayer

Reproductor de video minimalista para Windows, hecho con Rust y [libmpv](https://mpv.io).

- El video ocupa la ventana y los controles aparecen solo al mover el cursor.
- Mica en las ventanas y acrílico sobre el video (Windows 11 22H2 o posterior).
- Video HDR directo y, si quieres, videos normales llevados a HDR en monitores compatibles.
- Decodificación por hardware, subtítulos, capítulos, capturas y lista de reproducción.

## Requisitos

Windows 10 u 11 de 64 bits. No hay que instalar nada más.

## Compilar

GitHub Actions compila cada cambio: el resultado queda en la pestaña **Actions**, como `VibePlayer-windows-x64`. Una etiqueta `v*` crea además una versión descargable.

En tu equipo, con [Rust](https://rustup.rs), copia `libmpv-2.dll` en `recursos/native` (ver [LEEME](recursos/native/LEEME.md)) y ejecuta:

```powershell
.\empaquetar.ps1
```

El programa queda en `publicado`. Con las herramientas GNU de Rust el `.exe` no lleva icono; con las de Microsoft, sí.

La prueba completa usa videos generados con ffmpeg y abre la ventana fuera de la pantalla:

```powershell
$env:VIBEPLAYER_PRUEBAS = "1"; cargo test
```

La versión 0.0.1, en C# y WPF, está en la etiqueta `v0.0.1`.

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

- libmpv y FFmpeg, bajo LGPL. Se enlazan como DLL reemplazable; detalles y código fuente en [recursos/native](recursos/native/LEEME.md).
- Google Sans, Inter, Geist, Manrope, Figtree y DM Sans, bajo SIL Open Font License. Licencias en [recursos/fonts](recursos/fonts). Son versiones estáticas (Regular y SemiBold) generadas a partir de las variables de Google Fonts.
