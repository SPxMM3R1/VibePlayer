# VibePlayer

Reproductor de video minimalista para Windows, hecho con Rust y [libmpv](https://mpv.io).

- El video ocupa toda la ventana, siempre en 16:9, y los controles flotan sobre él solo al mover el cursor.
- Sin barra superior: el título y los botones de la ventana están en el panel de controles.
- Paneles curvos de vidrio sobre el video (Windows 11; en Windows 10 son translúcidos, sin desenfoque).
- La ventana vacía deja ver el escritorio esmerilado con Acrílico o Mica (Windows 11 22H2 o posterior); Acrílico difumina lo que haya detrás y Mica solo el fondo de escritorio. En el resto se usa el arte oscuro. Se elige en Configuración → General.
- Video HDR directo y, si quieres, videos normales llevados a HDR en monitores compatibles.
- Decodificación por GPU, con selector: D3D11VA, NVDEC, Vulkan Video, D3D12VA, DXVA2 o procesador.
- Subtítulos, capítulos, capturas y lista de reproducción.

## Instalar

1. Descarga [VibePlayer-instalador.exe](https://github.com/SPxMM3R1/VibePlayer/releases/latest/download/VibePlayer-instalador.exe).
2. Ábrelo y sigue los pasos. No pide permisos de administrador ni instala nada más.

Funciona en Windows 10 (1809 o posterior) y 11 de 64 bits. El instalador no está firmado, así que Windows puede mostrar un aviso de SmartScreen la primera vez.

Para abrir tus videos siempre con VibePlayer, elige los formatos en Configuración → Archivos y confírmalo en la página de Windows que se abre.

## Actualizaciones

VibePlayer consulta las versiones de este repositorio como máximo cada 12 horas. Si hay una nueva, la descarga, comprueba su huella SHA-256 y la instala al cerrar la aplicación, sin interrumpir el video. También puedes instalarla al momento desde el botón que aparece sobre los controles. Se desactiva en Configuración → General. La consulta no envía datos personales ni de tus archivos.

## Compilar

GitHub Actions compila cada cambio en `main` y prueba el instalador en un Windows limpio; el resultado queda en la pestaña **Actions**. Para publicar una versión, cambia `version` en `Cargo.toml` y sube una etiqueta con el mismo número, por ejemplo `v0.0.5`: las copias instaladas la recibirán solas.

En tu equipo, con [Rust](https://rustup.rs), copia `libmpv-2.dll` en `recursos/native` (ver [LEEME](recursos/native/LEEME.md)) y ejecuta:

```powershell
.\empaquetar.ps1
```

El programa queda en `publicado`, y `instalador.iss` crea el instalador con Inno Setup 6. Con las herramientas GNU de Rust el `.exe` no lleva icono; con las de Microsoft, sí.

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
