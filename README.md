# VibePlayer

Reproductor de video minimalista para Windows, hecho con Rust y [libmpv](https://mpv.io).

- El video ocupa toda la ventana, siempre en 16:9, y los controles flotan sobre él solo al mover el cursor.
- Sin barra superior: el título y los botones de la ventana están en el panel de controles.
- Paneles curvos de vidrio sobre el video (Windows 11; en Windows 10 son translúcidos, sin desenfoque).
- Sin vídeo no hay ventana: solo flota la barra de controles, con el icono de VibePlayer en la barra de tareas. Al abrir un vídeo aparece la ventana en su tamaño y posición de siempre; al detenerlo, vuelve a quedar solo la barra.
- Abre enlaces directos de vídeo o streaming (HTTPS, HLS, DASH, RTSP…) con Ctrl+U o desde el menú contextual, con historial de recientes. Las páginas web como YouTube no se reproducen.
- Video HDR directo y, si quieres, videos normales llevados a HDR en monitores compatibles.
- Modo experimental de calidad, opcional, con perfiles, FSR, CAS, luz, movimiento, deband, grano y perfiles de audio. Apagado por defecto: las mejoras clásicas no cambian.
- Decodificación por GPU, con selector: D3D11VA, NVDEC, Vulkan Video, D3D12VA, DXVA2 o procesador.
- Subtítulos, capítulos, capturas y lista de reproducción.

## Instalar

1. Descarga [VibePlayer-instalador.exe](https://github.com/SPxMM3R1/VibePlayer/releases/latest/download/VibePlayer-instalador.exe).
2. Ábrelo y sigue los pasos. No pide permisos de administrador ni instala nada más.

Funciona en Windows 10 (1809 o posterior) y 11 de 64 bits. El instalador no está firmado, así que Windows puede mostrar un aviso de SmartScreen la primera vez.

Para abrir tus videos siempre con VibePlayer, elige los formatos en Configuración → Archivos y confírmalo en la página de Windows que se abre.

## Actualizaciones

VibePlayer consulta las versiones de este repositorio como máximo cada 12 horas. Si hay una nueva, la descarga, comprueba su huella SHA-256 y la instala al cerrar la aplicación, sin interrumpir el video. También puedes instalarla al momento desde el botón que aparece sobre los controles. Se desactiva en Configuración → General. La consulta no envía datos personales ni de tus archivos.

## Calidad experimental

En **Configuración → Experimental** se puede activar un modo con otro motor de imagen y sonido. Está apagado por defecto: mientras el interruptor esté apagado, las cinco mejoras clásicas, su panel, el menú y los ajustes guardados funcionan exactamente igual que antes.

Al activarlo, el panel de Mejoras y el submenú Mejoras pasan a ser **Calidad experimental**:

- Perfiles **Natural, Cine, Deporte, Anime, Noche** y **Personalizado**.
- **Escalado** (auto o FSR 1.0, solo cuando el video se amplía), **Detalle** con CAS en tres niveles, **Luz** (suave o noche), **Movimiento** (automático solo si los fps no encajan con el monitor, suave o intenso), **HDR** automático con niveles, **Deband** y **Grano**.
- **Audio** con perfiles Igualar volumen, Voces y Noche, siempre con limitador de picos; el audio directo (bitstream) no se procesa y se indica.
- **Comparar en mitades (interruptor)**: un clic en *Activar comparación en mitades* oculta la ventana de calidad y divide el vídeo en dos mitades, con el original a la izquierda y el resultado mejorado a la derecha. La comparación sigue activa al soltar el botón; para quitarla, vuelve a pulsar el interruptor *Mitad y mitad* de arriba (o pulsa Esc) y reaparece el diálogo. Las mejoras nunca se apagan.
- **Protección de rendimiento**: si aparecen fotogramas perdidos, reduce temporalmente la mejora más costosa y avisa.

Los ajustes experimentales se guardan aparte de los clásicos. Al apagar el interruptor vuelven exactamente los ajustes clásicos; al encenderlo por primera vez, las mejoras clásicas activas se trasladan a sus equivalentes nuevos. En modo experimental, el HDR se controla desde el panel de calidad en lugar de la casilla de Configuración → Vídeo.

La comparación dividida sigue el mismo enfoque que el Demo Mode de Splash: el motor principal sigue reproduciendo con todas las mejoras en la mitad derecha y un segundo motor sin procesar pinta el original en la izquierda, separados por una línea vertical. El audio continúa con el perfil activo. No está disponible con el vídeo girado ni con recortes de contenedor.

## Compilar

GitHub Actions compila cada cambio en `main` y ejecuta las pruebas unitarias, las de integración (con ffmpeg) y las del instalador en un Windows limpio; el resultado queda en la pestaña **Actions**. Para publicar una versión, cambia `version` en `Cargo.toml` y sube una etiqueta con el mismo número, por ejemplo `v0.0.11`: las copias instaladas la recibirán solas. El número se escribe siempre como `x.x.xx` (un dígito, un dígito y dos dígitos), sin añadir más dígitos: tras `0.0.99` se pasa a `0.1.00`, y tras `0.9.99`, a `1.0.00`. El CI rechaza cualquier otro formato.

En tu equipo, con [Rust](https://rustup.rs), copia `libmpv-2.dll` en `recursos/native` (ver [LEEME](recursos/native/LEEME.md)) y ejecuta:

```powershell
.\empaquetar.ps1
```

El programa queda en `publicado`, y `instalador.iss` crea el instalador con Inno Setup 6. Con las herramientas GNU de Rust el `.exe` no lleva icono; con las de Microsoft, sí.

La prueba completa usa videos generados con ffmpeg y abre la ventana fuera de la pantalla, sin tomar el foco ni aparecer en la barra de tareas, y sin usar la salida de audio real:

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
| Ctrl+O, Ctrl+U, Ctrl+S | Abrir, abrir URL, configuración |

## Licencia

VibePlayer se distribuye bajo la licencia MIT; ver [LICENSE](LICENSE).

## Componentes de terceros

- libmpv y FFmpeg, bajo LGPL. Se enlazan como DLL reemplazable; detalles y código fuente en [recursos/native](recursos/native/LEEME.md).
- Shaders FSR 1.0 (EASU + RCAS) y CAS, derivados de AMD FidelityFX (MIT) y adaptados a mpv; créditos y licencia en [recursos/shaders/LICENCIAS.txt](recursos/shaders/LICENCIAS.txt).
- Google Sans, Inter, Geist, Manrope, Figtree y DM Sans, bajo SIL Open Font License. Licencias en [recursos/fonts](recursos/fonts). Son versiones estáticas (Regular y SemiBold) generadas a partir de las variables de Google Fonts.
