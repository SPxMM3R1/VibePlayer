# libmpv

`libmpv-2.dll` (64 bits, LGPL), compilación `2026-12-21-af4a2cd749` de [mpv-winbuild](https://github.com/zhongfly/mpv-winbuild).

- Archivo: `mpv-dev-lgpl-x86_64-20261221-git-af4a2cd749.7z`
- SHA-256: `32f644986efc0fe61088b572259d8897933c437a3825d08a1530687bd497e58a`

mpv-winbuild borra sus versiones antiguas, así que hay una copia sin cambios en la versión `libmpv` de este repositorio:

```powershell
gh release download libmpv --dir recursos/native
```

El DLL no se guarda en git.

## Código fuente

- mpv: https://github.com/mpv-player/mpv (commit `af4a2cd749`)
- FFmpeg: https://github.com/FFmpeg/FFmpeg
- Recetas de compilación: https://github.com/shinchiro/mpv-winbuild-cmake

Las licencias están en `LICENSE.LGPL` (mpv) y `COPYING.LGPLv3` (FFmpeg). Para actualizar libmpv, cambia el archivo y la huella en `.github/workflows/compilar.yml`.
