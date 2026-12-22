# Compila VibePlayer y deja en "publicado" todo lo que necesita para funcionar.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
if (-not (Test-Path recursos/native/libmpv-2.dll)) { throw "Falta recursos/native/libmpv-2.dll (ver recursos/native/LEEME.md)" }
cargo build --release --locked
if ($LASTEXITCODE) { exit 1 }
New-Item -ItemType Directory -Force publicado/fonts, publicado/shaders, publicado/licencias-libmpv | Out-Null
Copy-Item target/release/VibePlayer.exe, recursos/native/libmpv-2.dll publicado -Force
Copy-Item recursos/fonts/* publicado/fonts -Force
Copy-Item recursos/shaders/* publicado/shaders -Force
Copy-Item recursos/native/LEEME.md, recursos/native/LICENSE.LGPL, recursos/native/COPYING.LGPLv3 publicado/licencias-libmpv -Force
