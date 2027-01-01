//! Prueba completa con videos generados. Necesita Windows, ffmpeg y libmpv-2.dll en recursos/native.
//!   $env:VIBEPLAYER_PRUEBAS = "1"; cargo test --release
//! La ventana se abre fuera de la pantalla, no toma el foco ni aparece en la barra de tareas, y no usa
//! la salida de audio real. Con VIBEPLAYER_CAPTURAS=carpeta, además se muestra unos segundos y guarda imágenes.
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    process::Command,
};
use vibeplayer::{
    app::{self, Act, Mouse, Options},
    player::Notice,
    settings::{ExpField, Settings, EXP_PRESETS, EXP_PROFILES, FONTS},
    win,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

thread_local!(static BAD: Cell<u32> = const { Cell::new(0) });
fn ok(name: &str, v: bool, note: impl std::fmt::Display) {
    if !v {
        BAD.set(BAD.get() + 1)
    }
    println!("{} {name}  [{note}]", if v { "ok   " } else { "FALLA" });
}
fn key(k: VIRTUAL_KEY, ctrl: bool) {
    app::with(|a| {
        let h = a
            .config
            .as_ref()
            .map(|c| c.w.h)
            .or_else(|| a.url.as_ref().map(|u| u.w.h))
            .or_else(|| a.calidad.as_ref().map(|q| q.w.h))
            .unwrap_or(a.main.h);
        a.shortcut(h.0 as isize, k.0, ctrl)
    });
    app::pump(350)
}
fn wait(ms: u64, f: impl Fn(&mut app::App) -> bool) -> bool {
    for _ in 0..ms / 20 {
        if app::with(&f) {
            return true;
        }
        app::pump(20)
    }
    false
}
fn click(over: bool, a: Act) -> bool {
    let at = app::with(|p| {
        let w = if over {
            &p.over
        } else {
            &p.config.as_ref().unwrap().w
        };
        w.hits
            .iter()
            .find(|h| h.1 == a)
            .map(|h| (w.h.0 as isize, h.0.x + h.0.w / 2.0, h.0.y + h.0.h / 2.0))
    });
    let Some((h, x, y)) = at else { return false };
    app::with(|p| {
        p.mouse(h, Mouse::Move, x as i32, y as i32);
        p.mouse(h, Mouse::Down, x as i32, y as i32);
        p.mouse(h, Mouse::Up, x as i32, y as i32)
    });
    app::pump(300);
    true
}
fn shot(h: HWND, file: &Path) {
    let r = win::window_rect(h);
    let (w, hh) = (r.right - r.left, r.bottom - r.top);
    unsafe {
        let s = GetDC(None);
        let d = CreateCompatibleDC(s);
        let b = CreateCompatibleBitmap(s, w, hh);
        SelectObject(d, b);
        let _ = BitBlt(d, 0, 0, w, hh, s, r.left, r.top, SRCCOPY);
        let mut i = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: w,
                biHeight: -hh,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * hh * 4) as usize];
        GetDIBits(
            d,
            b,
            0,
            hh as u32,
            Some(px.as_mut_ptr() as _),
            &mut i,
            DIB_RGB_COLORS,
        );
        let mut f = b"BM".to_vec();
        f.extend((54 + px.len() as u32).to_le_bytes());
        f.extend([0; 4]);
        f.extend(54u32.to_le_bytes());
        f.extend(std::slice::from_raw_parts(
            &i.bmiHeader as *const _ as *const u8,
            40,
        ));
        f.extend(px);
        let _ = std::fs::write(file, f);
        let _ = DeleteDC(d);
        ReleaseDC(None, s);
    }
}

/// Servidor HTTP mínimo para probar la reproducción de una URL local, con soporte de Range.
fn serve_http(path: PathBuf) -> u16 {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let data = std::sync::Arc::new(std::fs::read(path).unwrap());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut s) = conn else { continue };
            let data = data.clone();
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let Ok(n) = s.read(&mut tmp) else { return };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16384 {
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buf);
                let (mut start, mut end, mut partial) =
                    (0usize, data.len().saturating_sub(1), false);
                for line in head.lines() {
                    if let Some(v) = line.strip_prefix("Range: bytes=") {
                        let (a, b) = v.split_once('-').unwrap_or((v, ""));
                        start = a.parse().unwrap_or(0);
                        end = if b.is_empty() {
                            end
                        } else {
                            b.parse().unwrap_or(end)
                        };
                        partial = true;
                    }
                }
                let end = end.min(data.len().saturating_sub(1));
                if start > end {
                    return;
                }
                let body = &data[start..=end];
                let range = if partial {
                    format!("Content-Range: bytes {start}-{end}/{}\r\n", data.len())
                } else {
                    String::new()
                };
                let header = format!("HTTP/1.1 {}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\n{range}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    if partial { "206 Partial Content" } else { "200 OK" }, body.len());
                let _ = s.write_all(header.as_bytes());
                let _ = s.write_all(body);
            });
        }
    });
    port
}

fn main() {
    if std::env::var_os("VIBEPLAYER_PRUEBAS").is_none() {
        println!("Prueba omitida: define VIBEPLAYER_PRUEBAS=1 para ejecutarla.");
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vibeplayer");
    let _ = std::fs::remove_dir_all(&d);
    let (v, base, data, shots) = (d.join("v"), d.join("base"), d.join("data"), d.join("shots"));
    for p in [
        &v,
        &base.join("fonts"),
        &base.join("shaders"),
        &data,
        &shots,
    ] {
        std::fs::create_dir_all(p).unwrap()
    }
    for (from, to) in [("fonts", "fonts"), ("shaders", "shaders")] {
        for f in std::fs::read_dir(root.join("recursos").join(from))
            .unwrap()
            .flatten()
        {
            std::fs::copy(f.path(), base.join(to).join(f.file_name())).unwrap();
        }
    }
    std::fs::hard_link(
        root.join("recursos/native/libmpv-2.dll"),
        base.join("libmpv-2.dll"),
    )
    .expect("falta recursos/native/libmpv-2.dll");
    let mut jobs: Vec<_> = (1..=2)
        .map(|n| {
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=s=1280x720:r=30:d=40",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=d=40",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-shortest",
                    "-movflags",
                    "+faststart",
                ])
                .arg(v.join(format!("Prueba {n}.mp4")))
                .spawn()
                .expect("falta ffmpeg")
        })
        .collect();
    jobs.push(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=640x360:r=30:d=45",
                "-f",
                "lavfi",
                "-i",
                "sine=d=45",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
                "-movflags",
                "+faststart",
            ])
            .arg(data.join("Pequeno.mp4"))
            .spawn()
            .expect("falta ffmpeg"),
    );
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1280x720:r=30:d=8",
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p10le",
            "-x265-params",
            "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc"
        ])
        .arg(d.join("hdr.mp4"))
        .status()
        .unwrap()
        .success());
    for mut j in jobs {
        assert!(j.wait().unwrap().success())
    }
    std::fs::write(
        v.join("Prueba 1.srt"),
        "1\n00:00:00,000 --> 00:00:39,000\nSubtítulo de prueba: ñ á é\n",
    )
    .unwrap();
    std::fs::write(d.join("malo.mp4"), "no es un video").unwrap();
    std::env::set_var("VIBEPLAYER_DATA", &data);
    std::env::set_var("VIBEPLAYER_BASE", &base);
    // Las asociaciones se escriben en una clave de prueba, no en las tuyas.
    std::env::set_var("VIBEPLAYER_REGISTRO", "Software\\VibePlayerPruebas");
    // Formato de la versión 0.0.1, con BOM.
    std::fs::write(data.join("settings.json"), format!("\u{feff}{{\"Volume\":0,\"AutoUpdate\":false,\"WindowWidth\":1000,\"WindowHeight\":608,\"CaptureFolder\":{:?}}}", shots.to_string_lossy())).unwrap();

    let t0 = std::time::Instant::now();
    app::start(
        vec![v.join("Prueba 1.mp4").to_string_lossy().into()],
        Options {
            activate: false,
            at: Some((-20000, 0)),
        },
    )
    .unwrap();
    println!("ventana en {} ms", t0.elapsed().as_millis());
    ok(
        "abre y avanza",
        wait(15000, |a| a.player.loaded && a.player.time > 0.2),
        format!("{} ms", t0.elapsed().as_millis()),
    );
    let time = || app::with(|a| a.player.time);
    macro_rules! is {
        ($f:expr) => {
            app::with(|a: &mut app::App| {
                let f: fn(&mut app::App) -> bool = $f;
                f(a)
            })
        };
    }
    let prop = |n: &str| app::with(|a| a.player.mpv.as_ref().unwrap().get(n)).unwrap_or_default();
    ok(
        "ventana visible con video",
        is!(|a| unsafe { IsWindowVisible(a.main.h).as_bool() }),
        "",
    );

    let t = time();
    key(VK_RIGHT, false);
    ok("derecha", time() - t > 8.0, time() - t);
    let t = time();
    key(VK_LEFT, false);
    ok("izquierda", time() - t < -7.0, time() - t);
    key(VK_SPACE, false);
    ok("pausa", is!(|a| a.player.paused), "");
    let t = time();
    key(VK_OEM_PERIOD, false);
    ok("fotograma", time() > t && time() - t < 0.1, time() - t);
    key(VK_SPACE, false);
    ok("sigue", is!(|a| !a.player.paused), "");
    key(VK_UP, false);
    ok("volumen +5", is!(|a| a.player.volume == 5.0), "");
    ok(
        "aviso de volumen",
        is!(|a| a.osd == Some(Notice::Text("Volumen 5 %".into()))),
        "",
    );
    key(VK_M, false);
    ok("silencio", is!(|a| a.player.muted), "");
    key(VK_M, false);
    key(VK_DOWN, false);
    ok("volumen -5", is!(|a| a.player.volume == 0.0), "");
    key(VK_V, false);
    ok("subtítulos no", is!(|a| !a.player.subs), "");
    key(VK_V, false);
    ok("subtítulos sí", is!(|a| a.player.subs), "");
    key(VK_R, false);
    ok("rotar", prop("video-rotate") == "90", prop("video-rotate"));
    key(VK_C, false);
    app::pump(400);
    ok(
        "captura",
        std::fs::read_dir(&shots).unwrap().count() == 1,
        "",
    );
    ok("lista = carpeta", is!(|a| a.player.items.len() == 2), "");
    key(VK_NEXT, false);
    ok(
        "siguiente",
        wait(3000, |a| {
            a.player.index == Some(1) && a.player.loaded && a.player.time > 0.0
        }),
        "",
    );
    ok("la rotación se reinicia", prop("video-rotate") == "0", "");
    key(VK_PRIOR, false);
    ok(
        "anterior",
        wait(3000, |a| a.player.index == Some(0) && a.player.time > 0.0),
        "",
    );
    app::with(|a| {
        a.player.settings.auto_next = true;
        a.player.seek_to(39.3, false)
    });
    ok(
        "pasa solo al siguiente",
        wait(4000, |a| a.player.index == Some(1)),
        "",
    );
    app::pump(500);
    app::with(|a| {
        a.player.settings.auto_next = false;
        a.player.seek_to(39.3, false)
    });
    ok(
        "fin sin avanzar",
        wait(4000, |a| a.player.ended && a.player.index == Some(1)),
        "",
    );
    key(VK_SPACE, false);
    ok(
        "repite tras el fin",
        wait(2000, |a| !a.player.ended && a.player.time < 3.0),
        time(),
    );

    app::with(|a| a.show_panel());
    app::pump(50);
    ok(
        "clic en pausa",
        click(true, Act::Play) && is!(|a| a.player.paused),
        "",
    );
    click(true, Act::Play);
    ok(
        "clic en la línea de tiempo",
        click(true, Act::Seek) && wait(1500, |a| (a.player.time - 20.0).abs() < 3.0),
        time(),
    );
    ok(
        "panel de mejoras",
        click(true, Act::Boosts)
            && click(true, Act::Boost(1))
            && prop("glsl-shaders").contains("detalle"),
        "",
    );
    for i in [0, 2, 3, 4] {
        click(true, Act::Boost(i));
    }
    ok(
        "todas las mejoras",
        prop("interpolation") == "yes"
            && prop("af").contains("dynaudnorm")
            && prop("gamma").starts_with('8'),
        format!("{} {} {}", prop("interpolation"), prop("af"), prop("gamma")),
    );
    ok(
        "HDR automático en video normal",
        prop("inverse-tone-mapping") == "yes" && prop("tone-mapping") == "bt.2446a",
        app::with(|a| a.player.gamma.clone()),
    );
    app::with(|a| {
        a.player
            .open(vec![d.join("hdr.mp4").to_string_lossy().into()])
    });
    ok(
        "no toca un video HDR",
        wait(5000, |a| a.player.is_hdr() && a.player.time > 0.0)
            && prop("inverse-tone-mapping") == "no"
            && prop("tone-mapping") == "auto",
        app::with(|a| a.player.gamma.clone()),
    );
    app::with(|a| {
        a.player
            .open(vec![v.join("Prueba 2.mp4").to_string_lossy().into()])
    });
    ok(
        "vuelve en el siguiente video normal",
        wait(5000, |a| {
            !a.player.is_hdr()
                && a.player.loaded
                && a.player.time > 0.0
                && !a.player.gamma.is_empty()
        }) && prop("inverse-tone-mapping") == "yes",
        "",
    );
    app::with(|a| a.show_panel());
    app::pump(100);
    for i in 0..5 {
        click(true, Act::Boost(i));
    }
    ok(
        "mejoras apagadas",
        prop("inverse-tone-mapping") == "no"
            && prop("interpolation") == "no"
            && prop("glsl-shaders").is_empty()
            && prop("gamma").starts_with('0')
            && prop("af").is_empty(),
        "",
    );
    click(true, Act::Boosts);
    ok(
        "volumen con el ratón",
        click(true, Act::Volume) && is!(|a| a.player.volume == 50.0),
        app::with(|a| a.player.volume),
    );
    app::with(|a| a.player.set_volume(0.0));
    ok(
        "silencio con el ratón",
        click(true, Act::Mute)
            && is!(|a| a.player.muted)
            && click(true, Act::Mute)
            && is!(|a| !a.player.muted),
        "",
    );
    ok(
        "los subtítulos suben sobre los controles",
        prop("sub-margin-y").parse::<f32>().is_ok_and(|v| v > 124.0),
        prop("sub-margin-y"),
    );
    ok(
        "información",
        click(true, Act::Info) && is!(|a| a.info.as_ref().is_some_and(|i| i.len() == 5)),
        app::with(|a| a.info.clone().unwrap_or_default().join(" | ")),
    );
    click(true, Act::Info);
    // El cursor sale del panel: sobre él, los controles no se ocultan.
    app::with(|a| {
        let h = a.over.h.0 as isize;
        a.mouse(h, Mouse::Move, 480, 200)
    });
    ok("el panel se oculta", wait(4000, |a| !a.panel), "");
    app::pump(100);
    ok(
        "los subtítulos bajan",
        prop("sub-margin-y").starts_with("14"),
        prop("sub-margin-y"),
    );

    key(VK_APPS, false);
    ok(
        "menú",
        is!(|a| a.popups.len() == 1),
        app::with(|a| {
            a.popups[0]
                .items
                .iter()
                .map(|i| format!("{}{}", i.label, if i.on { "" } else { "-" }))
                .collect::<Vec<_>>()
                .join("/")
        }),
    );
    for _ in 0..6 {
        key(VK_DOWN, false)
    }
    key(VK_RIGHT, false);
    ok("submenú con el teclado", is!(|a| a.popups.len() == 2), "");
    key(VK_ESCAPE, false);
    key(VK_ESCAPE, false);
    ok("menú cerrado", is!(|a| a.popups.is_empty()), "");
    key(VK_L, false);
    ok("lista abre", is!(|a| a.list.is_some()), "");
    let inside = app::with(|a| {
        let (l, m) = (
            win::window_rect(a.list.as_ref().unwrap().w.h),
            win::window_rect(a.main.h),
        );
        (
            l.left > m.left && l.right < m.right && l.top > m.top && l.bottom < m.bottom,
            l,
        )
    });
    ok(
        "la lista flota dentro de la ventana",
        inside.0,
        format!("{:?}", inside.1),
    );
    key(VK_L, false);
    ok("lista cierra", is!(|a| a.list.is_none()), "");

    key(VK_S, true);
    ok("configuración abre", is!(|a| a.config.is_some()), "");
    ok(
        "casilla",
        click(false, Act::Row(1, 1)) && is!(|a| a.player.settings.auto_next),
        "",
    );
    click(false, Act::Row(0, 1));
    ok(
        "desplegable de fuentes",
        is!(|a| a.popups.len() == 1 && a.popups[0].items.len() == FONTS.len()),
        "",
    );
    for _ in 0..3 {
        key(VK_DOWN, false)
    }
    key(VK_RETURN, false);
    ok(
        "cambia la fuente",
        is!(|a| a.player.settings.ui_font == FONTS[2]),
        app::with(|a| a.player.settings.ui_font.clone()),
    );
    click(false, Act::Tab(3));
    click(false, Act::Row(0, 3));
    for _ in 0..3 {
        key(VK_DOWN, false)
    }
    key(VK_RETURN, false);
    ok(
        "color de subtítulos",
        prop("sub-color").to_uppercase().contains("8FE3FF"),
        prop("sub-color"),
    );
    click(false, Act::Cancel);
    ok(
        "cancelar deshace",
        is!(|a| a.config.is_none()
            && a.player.settings.ui_font == FONTS[0]
            && !a.player.settings.auto_next)
            && !prop("sub-color").to_uppercase().contains("8FE3FF"),
        prop("sub-color"),
    );
    let hw_current = prop("hwdec-current");
    let decoders: &[(&str, &str, &str)] = if hw_current.is_empty() || hw_current == "no" {
        println!("omitido: decodificación por GPU no disponible en este equipo");
        &[]
    } else {
        &[
            ("D3D11VA", "d3d11va", "d3d11"),
            ("NVDEC (NVIDIA)", "nvdec", "winvk"),
            ("Vulkan Video", "vulkan", "winvk"),
            ("D3D12VA (copia)", "d3d12va-copy", "d3d11"),
            ("DXVA2 (copia)", "dxva2-copy", "d3d11"),
            ("Procesador", "no", "d3d11"),
            ("Automático", "d3d11va", "d3d11"),
        ]
    };
    for (name, want, ctx) in decoders.iter().copied() {
        // Con el video en marcha, desde el desplegable de Configuración.
        key(VK_S, true);
        click(false, Act::Tab(1));
        click(false, Act::Row(0, 1));
        let at = app::with(|a| a.popups[0].items.iter().position(|i| i.label == name)).expect(name);
        for _ in 0..=at {
            app::with(|a| {
                let h = a.config.as_ref().unwrap().w.h;
                a.shortcut(h.0 as isize, VK_DOWN.0, false)
            })
        }
        key(VK_RETURN, false);
        click(false, Act::Accept);
        let get = |n: &str| prop(n);
        let mut good = false;
        for _ in 0..40 {
            app::pump(100);
            if get("hwdec-current") == want && get("current-gpu-context") == ctx {
                good = true;
                break;
            }
        }
        let t = time();
        app::pump(700);
        ok(
            &format!("decodificador {name}"),
            good && time() != t && is!(|a| a.player.loaded),
            format!(
                "{} por {}",
                get("hwdec-current"),
                get("current-gpu-context")
            ),
        );
    }
    ok(
        "recuerda el decodificador",
        {
            app::with(|a| {
                a.edit(|s| s.decoder = "Vulkan Video".into());
                a.player.settings.save()
            });
            Settings::load().decoder == "Vulkan Video"
        },
        "",
    );
    app::with(|a| a.edit(|s| s.decoder = "Automático".into()));
    app::pump(500);
    key(VK_S, true);
    click(false, Act::Row(1, 2));
    click(false, Act::Accept);
    ok("aceptar guarda", Settings::load().resume, "");
    app::with(|a| a.edit(|s| s.resume = false));

    let size = || app::with(|a| win::client(a.over.h));
    let (full, _) = app::with(|a| win::monitor(a.main.h));
    let old = size();
    app::with(|a| a.fullscreen());
    app::pump(300);
    ok(
        "pantalla completa",
        size() == (full.right - full.left, full.bottom - full.top),
        format!("{:?}", size()),
    );
    app::with(|a| a.fullscreen());
    app::pump(300);
    ok("vuelve al tamaño", size() == old, format!("{:?}", size()));
    app::with(|a| a.maximize());
    app::pump(500);
    let work = app::with(|a| win::monitor(a.main.h).1);
    ok(
        "maximizar respeta la barra de tareas",
        size().1 <= work.bottom - work.top && size().0 == work.right - work.left,
        format!("{:?}", size()),
    );
    app::with(|a| a.maximize());
    app::pump(500);
    ok("restaurar", size() == old, format!("{:?}", size()));

    ok(
        "abre con el tamaño guardado",
        old == (1000, 563),
        format!("{old:?}"),
    );
    let main = app::with(|a| a.main.h);
    let big_screen = (work.right - work.left) >= 1200 && (work.bottom - work.top) >= 700;
    if big_screen {
        unsafe {
            let _ = SetWindowPos(
                main,
                None,
                0,
                0,
                1100,
                700,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            SendMessageW(main, WM_EXITSIZEMOVE, WPARAM(0), LPARAM(0));
        }
        app::pump(200);
        let s = Settings::load();
        ok(
            "guarda el tamaño nuevo",
            (s.window_width, s.window_height, s.maximized) == (1100.0, 619.0, false),
            format!("{} × {}", s.window_width, s.window_height),
        );
    } else {
        println!("omitido: guardar tamaño grande (pantalla pequeña)");
    }

    // Cada borde y esquina, con un arrastre que rompería la proporción.
    let mut bad = vec![];
    for edge in 1..=8usize {
        for (dx, dy) in [(-150, 40), (170, -30), (-900, -900), (6000, 6000)] {
            let from = win::window_rect(main);
            let mut a = from;
            if matches!(edge, 1 | 4 | 7) {
                a.left -= dx
            } else if matches!(edge, 2 | 5 | 8) {
                a.right += dx
            }
            if matches!(edge, 3..=5) {
                a.top -= dy
            } else if matches!(edge, 6..=8) {
                a.bottom += dy
            }
            unsafe {
                SendMessageW(main, WM_SIZING, WPARAM(edge), LPARAM(&mut a as *mut _ as _));
            }
            let (w, h) = (a.right - a.left, a.bottom - a.top);
            let still = (if matches!(edge, 1 | 4 | 7) {
                a.right == from.right
            } else {
                a.left == from.left
            }) && (if matches!(edge, 3..=5) {
                a.bottom == from.bottom
            } else {
                a.top == from.top
            });
            if (h as f32 - w as f32 * 9.0 / 16.0).abs() > 0.51
                || w < 680
                || h > work.bottom - work.top
                || !still
            {
                bad.push((edge, dx, w, h))
            }
        }
    }
    ok(
        "arrastrar un borde mantiene 16:9",
        bad.is_empty(),
        format!("{bad:?}"),
    );
    let half = |w, h| {
        unsafe {
            let _ = SetWindowPos(
                main,
                None,
                0,
                0,
                w,
                h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        app::pump(200);
        size()
    };
    if big_screen {
        let (a, b) = (half(1280, 1392), half(1600, 500));
        ok(
            "acoplar mantiene 16:9",
            a == (1280, 720) && b == (889, 500),
            format!("{a:?} {b:?}"),
        );
    } else {
        let b = half(1600, 500);
        ok("acoplar mantiene 16:9", b == (889, 500), format!("{b:?}"));
    }
    // En la ventana más pequeña quedan los botones básicos y ninguno se sale ni se encima.
    half(600, 300);
    app::with(|a| {
        a.show_panel();
        a.repaint()
    });
    app::pump(200);
    let hits: Vec<_> = app::with(|a| {
        a.over
            .hits
            .iter()
            .filter(|h| h.1 != Act::Nothing)
            .map(|h| (h.1, h.0))
            .collect()
    });
    let clash = |hits: &[(Act, vibeplayer::gfx::R)], w: f32| {
        hits.iter()
            .enumerate()
            .filter(|(i, (_, a))| {
                a.x < 20.0
                    || a.x + a.w > w - 20.0
                    || hits[..*i].iter().any(|(_, b)| {
                        a.x + 0.1 < b.x + b.w
                            && b.x + 0.1 < a.x + a.w
                            && a.y < b.y + b.h
                            && b.y < a.y + a.h
                    })
            })
            .map(|h| h.1 .0)
            .collect::<Vec<_>>()
    };
    ok(
        "ventana mínima",
        size() == (680, 383)
            && clash(&hits, 680.0).is_empty()
            && [
                Act::Play,
                Act::Prev,
                Act::Next,
                Act::List,
                Act::Sound,
                Act::Min,
                Act::Max,
                Act::Close,
            ]
            .iter()
            .all(|a| hits.iter().any(|h| h.0 == *a)),
        format!("{:?}", clash(&hits, 680.0)),
    );
    ok(
        "volumen en la ventana mínima",
        click(true, Act::Sound) && click(true, Act::Volume) && is!(|a| a.player.volume == 50.0),
        "",
    );
    click(true, Act::Sound);
    app::with(|a| a.player.set_volume(0.0));
    let mut bad = vec![];
    for w in (680..1900).step_by(61) {
        let (w, _) = half(w, 9999);
        app::with(|a| {
            a.show_panel();
            a.repaint()
        });
        app::pump(30);
        let hits: Vec<_> = app::with(|a| {
            a.over
                .hits
                .iter()
                .filter(|h| h.1 != Act::Nothing)
                .map(|h| (h.1, h.0))
                .collect()
        });
        let c = clash(&hits, w as f32);
        if !c.is_empty() {
            bad.push((w, c))
        }
    }
    ok(
        "los controles caben en cualquier ancho",
        bad.is_empty(),
        format!("{bad:?}"),
    );
    half(1100, 619);

    use vibeplayer::assoc;
    assoc::register(&["avi".into()]); // estado previo: AVI ya era de VibePlayer
    key(VK_S, true);
    click(false, Act::Tab(4));
    click(false, Act::AllExt);
    click(false, Act::Ext(0));
    click(false, Act::Ext(1));
    click(false, Act::Associate);
    click(false, Act::Cancel);
    let of = |e: &str| {
        (
            assoc::get(&format!("Classes\\.{e}"), "").unwrap_or_default(),
            assoc::get(
                "VibePlayer\\Capabilities\\FileAssociations",
                &format!(".{e}"),
            )
            .unwrap_or_default(),
        )
    };
    let mine = "VibePlayer.Archivo".to_string();
    ok(
        "asocia solo los marcados",
        of("mkv") == (mine.clone(), mine.clone())
            && of("mp4").0 == mine
            && of("avi") == Default::default()
            && of("mp3") == Default::default(),
        format!("{:?} {:?}", of("mkv"), of("avi")),
    );
    ok(
        "el comando abre este programa",
        assoc::get("Classes\\VibePlayer.Archivo\\shell\\open\\command", "")
            .is_some_and(|c| c.ends_with(".exe\" \"%1\"")),
        "",
    );
    ok(
        "recuerda los formatos",
        Settings::load().video_types == ["mkv", "mp4"],
        "",
    );
    let _ = Command::new("reg")
        .args(["delete", "HKCU\\Software\\VibePlayerPruebas", "/f"])
        .output();

    if let Some(out) = std::env::var_os("VIBEPLAYER_CAPTURAS").map(PathBuf::from) {
        let go = |y| unsafe {
            let _ = SetWindowPos(
                main,
                HWND_TOPMOST,
                200,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        };
        app::with(|a| {
            a.player.go(0);
        });
        go(150);
        app::pump(900);
        // Fotogramas perdidos en 4 s de reproducción estable, sin contar la apertura ni el cambio de modo.
        let lost = |hdr: bool| {
            app::with(|a| {
                a.edit(|s| s.auto_hdr = hdr);
                a.player.seek_to(1.0, false)
            });
            app::pump(1500);
            let n = || {
                app::with(|a| {
                    let m = a.player.mpv.as_ref().unwrap();
                    m.number("frame-drop-count") + m.number("decoder-frame-drop-count")
                })
            };
            let from = n();
            app::pump(4000);
            n() - from
        };
        let (off, on) = (lost(false), lost(true));
        ok(
            "fluido con HDR automático",
            on <= off + 2.0,
            format!("perdidos en 4 s: {off} sin HDR, {on} con HDR"),
        );
        let save = |h, n: &str| {
            app::pump(450);
            shot(h, &out.join(format!("{n}.bmp")))
        };
        let to = |x, y| {
            app::with(|a| {
                let h = a.over.h.0 as isize;
                a.mouse(h, Mouse::Move, x, y)
            })
        };
        to(480, 100);
        save(main, "a-video");
        app::with(|a| {
            a.act(Act::Boosts);
            a.act(Act::Info)
        });
        save(main, "b-mejoras");
        app::with(|a| {
            a.act(Act::Boosts);
            a.act(Act::Info);
            a.menu(Some((330.0, 20.0)))
        });
        for _ in 0..7 {
            key(VK_DOWN, false)
        }
        key(VK_RIGHT, false);
        save(main, "c-menu");
        app::with(|a| a.close_popups(0));
        to(480, 200);
        ok("panel oculto a la vista", wait(4000, |a| !a.panel), "");
        save(main, "d-oculto");
        key(VK_S, true);
        let c = app::with(|a| a.config.as_ref().unwrap().w.h);
        for i in 0..6 {
            click(false, Act::Tab(i));
            save(c, &format!("e-config{i}"));
        }
        click(false, Act::Tab(1));
        click(false, Act::Row(0, 1));
        save(c, "f-desplegable");
        key(VK_ESCAPE, false);
        click(false, Act::Cancel);
        key(VK_L, false);
        save(main, "g-lista");
        half(680, 383);
        app::with(|a| a.show_panel());
        save(main, "h-minima");
        key(VK_L, false);
        half(1100, 619);
        key(VK_U, true);
        let uh = app::with(|a| a.url.as_ref().unwrap().w.h);
        save(uh, "j-url");
        key(VK_A, true);
        for ch in "www.youtube.com/watch?v=abc".chars() {
            app::send(app::Ev::Char(uh.0 as isize, ch as u32));
        }
        key(VK_RETURN, false);
        save(uh, "k-url-error");
        key(VK_ESCAPE, false);
        app::with(|a| {
            a.update = vibeplayer::update::Status::Available("9.9.9".into());
            a.act(Act::Stop);
            a.repaint()
        });
        save(main, "i-inicio");
        go(-20000);
    }
    let before_size = app::with(|a| win::client(a.over.h));
    app::with(|a| {
        a.player
            .open(vec![d.join("malo.mp4").to_string_lossy().into()])
    });
    ok(
        "archivo inválido",
        wait(3000, |a| {
            !a.player.loaded && matches!(a.osd, Some(Notice::Text(_)))
        }),
        app::with(|a| format!("{:?}", a.osd)),
    );
    ok(
        "sin video solo queda la barra",
        is!(|a| !unsafe { IsWindowVisible(a.main.h).as_bool() }
            && unsafe { IsWindowVisible(a.over.h).as_bool() }),
        "",
    );
    ok(
        "el tamaño no cambia sin video",
        app::with(|a| {
            let r = win::window_rect(a.main.h);
            win::client(a.over.h) == before_size
                && ((r.right - r.left), (r.bottom - r.top)) == before_size
        }),
        format!("{:?}", before_size),
    );
    key(VK_S, true);
    ok(
        "configuración sin video",
        is!(|a| a.config.is_some() && !unsafe { IsWindowVisible(a.main.h).as_bool() }),
        "",
    );
    click(false, Act::Cancel);
    key(VK_U, true);
    ok(
        "diálogo URL sin video",
        is!(|a| a.url.is_some() && !unsafe { IsWindowVisible(a.main.h).as_bool() }),
        "",
    );
    key(VK_ESCAPE, false);
    ok("URL sin video se cancela", is!(|a| a.url.is_none()), "");
    app::with(|a| {
        a.player
            .open(vec![v.join("Prueba 1.mp4").to_string_lossy().into()])
    });
    ok(
        "la ventana vuelve con el video",
        wait(5000, |a| {
            a.player.loaded && unsafe { IsWindowVisible(a.main.h).as_bool() }
        }),
        "",
    );
    ok(
        "mismo tamaño al volver",
        app::with(|a| {
            let r = win::window_rect(a.main.h);
            ((r.right - r.left), (r.bottom - r.top)) == before_size
        }),
        "",
    );

    // Abrir URL: diálogo, validación y reproducción real desde un servidor local.
    key(VK_U, true);
    ok("diálogo URL abre", is!(|a| a.url.is_some()), "");
    let h = app::with(|a| a.url.as_ref().unwrap().w.h.0 as isize);
    key(VK_A, true);
    for c in "no es url".chars() {
        app::send(app::Ev::Char(h, c as u32));
    }
    key(VK_RETURN, false);
    ok(
        "URL inválida avisa",
        is!(|a| a.url.as_ref().is_some_and(|u| u.error.is_some())),
        app::with(|a| format!("{:?}", a.url.as_ref().and_then(|u| u.error.clone()))),
    );
    key(VK_A, true);
    for c in "www.youtube.com/watch?v=abc".chars() {
        app::send(app::Ev::Char(h, c as u32));
    }
    key(VK_RETURN, false);
    ok(
        "las páginas web no se reproducen",
        is!(|a| a
            .url
            .as_ref()
            .and_then(|u| u.error.as_deref())
            .is_some_and(|e| e.contains("páginas web"))),
        "",
    );
    key(VK_ESCAPE, false);
    ok("URL se cancela", is!(|a| a.url.is_none()), "");
    let port = serve_http(v.join("Prueba 1.mp4"));
    let url = format!("http://127.0.0.1:{port}/prueba.mp4");
    key(VK_U, true);
    let h = app::with(|a| a.url.as_ref().unwrap().w.h.0 as isize);
    key(VK_A, true);
    for c in url.chars() {
        app::send(app::Ev::Char(h, c as u32));
    }
    key(VK_RETURN, false);
    ok(
        "reproduce una URL",
        wait(10000, |a| {
            a.player.loaded
                && a.player.current().is_some_and(|p| p == url.as_str())
                && a.player.time > 0.2
        }),
        app::with(|a| format!("{:?}", a.player.current())),
    );
    let recent_ok = app::with(|a| {
        a.player
            .settings
            .recent_urls
            .first()
            .is_some_and(|u| u == &url)
            && a.url.is_none()
    });
    ok("guarda la URL en recientes", recent_ok, "");
    key(VK_U, true);
    ok("diálogo URL con recientes", is!(|a| a.url.is_some()), "");
    key(VK_ESCAPE, false);
    ok("URL con recientes se cancela", is!(|a| a.url.is_none()), "");

    // Modo experimental de calidad: migración, motor, diálogo, comparación y vuelta al modo clásico.
    app::with(|a| {
        a.edit(|s| {
            s.detail = true;
            s.light = true;
            s.smooth = true;
            s.auto_hdr = true;
            s.audio_boost = true;
            // La protección automática se prueba aparte: en equipos lentos reduce el perfil mientras
            // se compilan los shaders y estas comprobaciones necesitan valores exactos.
            s.exp_perf_guard = false;
        })
    });
    key(VK_S, true);
    click(false, Act::Tab(5));
    ok(
        "pestaña Experimental",
        is!(|a| a.config.as_ref().is_some_and(|c| c.tab == 5)),
        "",
    );
    ok(
        "interruptor experimental visible",
        is!(|a| a.config.as_ref().is_some_and(|c| c
            .w
            .hits
            .iter()
            .any(|(_, x)| *x == Act::Experimental))),
        "",
    );
    click(false, Act::Experimental);
    ok(
        "experimental se activa",
        is!(|a| a.player.settings.experimental),
        "",
    );
    click(false, Act::Accept);
    ok(
        "migración de mejoras clásicas",
        is!(|a| {
            let s = &a.player.settings;
            s.experimental
                && s.exp_migrated
                && s.exp_values() == [0, 2, 1, 1, 1, 0, 0, 1]
                && s.detail
                && s.light
                && s.smooth
                && s.auto_hdr
                && s.audio_boost
        }),
        app::with(|a| format!("{:?}", a.player.settings.exp_values())),
    );
    let guardado = Settings::load();
    ok(
        "experimental se guarda",
        guardado.experimental
            && guardado.exp_migrated
            && guardado.exp_values() == [0, 2, 1, 1, 1, 0, 0, 1],
        "",
    );
    let sh = prop("glsl-shaders");
    ok(
        "motor experimental aplica",
        sh.contains("cas_normal.glsl")
            && sh.contains("luz_suave.glsl")
            && !sh.contains("fsr.glsl")
            && prop("gamma").starts_with('0')
            && prop("contrast").starts_with('0')
            && prop("af").contains("alimiter")
            && prop("deband") == "no",
        format!(
            "shaders={sh} gamma={} contrast={} af={} deband={}",
            prop("gamma"),
            prop("contrast"),
            prop("af"),
            prop("deband")
        ),
    );

    app::with(|a| a.act(Act::Boosts));
    ok(
        "diálogo Calidad abre",
        is!(|a| a.calidad.is_some() && a.popups.is_empty()),
        "",
    );
    let controles = app::with(|a| {
        let q = a.calidad.as_ref().unwrap();
        [
            Act::CalidadProfile(1),
            Act::CalidadSet(ExpField::Scale, 2),
            Act::CalidadSet(ExpField::Detail, 3),
            Act::CalidadSet(ExpField::Light, 2),
            Act::CalidadSet(ExpField::Motion, 2),
            Act::CalidadSet(ExpField::Hdr, 2),
            Act::CalidadSet(ExpField::Deband, 3),
            Act::CalidadSet(ExpField::Grain, 2),
            Act::CalidadSet(ExpField::Audio, 2),
            Act::CalidadCompare,
            Act::CalidadClose,
        ]
        .iter()
        .all(|w| q.w.hits.iter().any(|(_, x)| x == w))
    });
    ok("controles del diálogo", controles, "");

    app::with(|a| a.act(Act::CalidadProfile(1)));
    ok(
        "perfil Cine",
        is!(|a| a.player.settings.exp_profile() == Some(1)
            && a.player.settings.exp_values() == EXP_PRESETS[1]),
        app::with(|a| format!("{:?}", a.player.settings.exp_values())),
    );
    let sh = prop("glsl-shaders");
    ok(
        "Cine aplica el motor al reducir",
        sh.contains("cas_normal.glsl")
            && sh.contains("luz_suave.glsl")
            && prop("scale") == "lanczos"
            && prop("scale-antiring").starts_with("0.0")
            && prop("af").contains("alimiter")
            && prop("deband") == "yes"
            && prop("deband-grain").starts_with("16")
            && prop("inverse-tone-mapping") == "yes",
        format!(
            "shaders={sh} scale={} antiring={} af={} deband={} grain={} inverse={}",
            prop("scale"),
            prop("scale-antiring"),
            prop("af"),
            prop("deband"),
            prop("deband-grain"),
            prop("inverse-tone-mapping")
        ),
    );

    app::with(|a| a.act(Act::CalidadSet(ExpField::Scale, 2)));
    app::pump(500);
    let vp = prop("vo-passes");
    ok(
        "FSR no actúa al reducir",
        prop("glsl-shaders").contains("fsr.glsl")
            && prop("scale") == "lanczos"
            && !vp.contains("VibePlayer: FSR 1.0"),
        format!(
            "{} | {}",
            prop("glsl-shaders"),
            vp.chars().take(200).collect::<String>()
        ),
    );

    let pequeno = data.join("Pequeno.mp4");
    app::with(|a| a.player.open(vec![pequeno.to_string_lossy().into()]));
    ok(
        "abre video pequeño para ampliar",
        wait(5000, |a| {
            a.player.loaded
                && a.player.time > 0.1
                && a.player
                    .current()
                    .is_some_and(|p| p.ends_with("Pequeno.mp4"))
        }),
        app::with(|a| format!("{:?}", a.player.current())),
    );
    app::pump(500);
    let vp = prop("vo-passes");
    ok(
        "FSR actúa al ampliar",
        prop("glsl-shaders").contains("fsr.glsl")
            && vp.contains("VibePlayer: FSR 1.0")
            && is!(|a| a.player.settings.exp_values()[ExpField::Scale.index()] == 2),
        format!(
            "{} | {}",
            prop("glsl-shaders"),
            vp.chars().take(260).collect::<String>()
        ),
    );
    app::with(|a| a.act(Act::CalidadSet(ExpField::Scale, 1)));
    app::pump(400);
    ok(
        "Auto usa el escalador al ampliar",
        prop("scale") == "ewa_lanczossharp"
            && prop("scale-antiring").starts_with("0.6")
            && !prop("glsl-shaders").contains("fsr.glsl"),
        format!("{} {}", prop("scale"), prop("scale-antiring")),
    );

    app::with(|a| {
        a.act(Act::CalidadSet(ExpField::Scale, 2));
        a.act(Act::CalidadSet(ExpField::Detail, 3));
        a.act(Act::CalidadSet(ExpField::Light, 2));
    });
    app::pump(500);
    let sh = prop("glsl-shaders");
    let vp = prop("vo-passes");
    ok(
        "FSR + detalle fuerte + luz noche",
        sh.contains("fsr.glsl")
            && sh.contains("cas_fuerte.glsl")
            && sh.contains("luz_noche.glsl")
            && prop("scale") == "lanczos"
            && vp.contains("VibePlayer: FSR 1.0")
            && vp.contains("realce de detalle")
            && vp.contains("realce de luz")
            && is!(|a| a.player.settings.exp_profile().is_none()),
        format!(
            "{sh} | vo-passes: {}",
            vp.chars().take(260).collect::<String>()
        ),
    );

    app::with(|a| a.act(Act::CalidadSet(ExpField::Motion, 2)));
    ok(
        "movimiento suave",
        prop("video-sync") == "display-resample"
            && prop("interpolation") == "yes"
            && prop("tscale") == "mitchell",
        format!(
            "{} {} {}",
            prop("video-sync"),
            prop("interpolation"),
            prop("tscale")
        ),
    );
    app::with(|a| a.act(Act::CalidadSet(ExpField::Motion, 3)));
    ok(
        "movimiento intenso",
        prop("video-sync") == "display-resample"
            && prop("interpolation") == "yes"
            && prop("tscale") == "oversample",
        "",
    );

    app::with(|a| a.act(Act::CalidadSet(ExpField::Hdr, 2)));
    ok(
        "HDR suave",
        prop("inverse-tone-mapping") == "yes"
            && prop("target-peak") == "300"
            && prop("tone-mapping") == "bt.2446a",
        format!(
            "{} {} {}",
            prop("inverse-tone-mapping"),
            prop("target-peak"),
            prop("tone-mapping")
        ),
    );
    app::with(|a| a.act(Act::CalidadSet(ExpField::Hdr, 3)));
    ok(
        "HDR normal",
        prop("inverse-tone-mapping") == "yes" && prop("target-peak") == "auto",
        prop("target-peak"),
    );

    app::with(|a| a.act(Act::CalidadSet(ExpField::Audio, 2)));
    let af = prop("af");
    ok(
        "audio Voces",
        af.contains("highpass=f=80") && af.contains("acompressor") && af.contains("alimiter"),
        af,
    );
    app::with(|a| a.act(Act::CalidadSet(ExpField::Audio, 3)));
    let af = prop("af");
    ok(
        "audio Noche",
        af.contains("threshold=0.08") && af.contains("alimiter"),
        af,
    );
    app::with(|a| a.edit(|s| s.bitstream = true));
    ok(
        "audio directo desactiva filtros",
        prop("af").is_empty() && is!(|a| a.player.settings.exp_audio == 3),
        "",
    );
    app::with(|a| a.edit(|s| s.bitstream = false));
    ok(
        "audio vuelve",
        prop("af").contains("highpass=f=50"),
        prop("af"),
    );

    app::with(|a| {
        a.act(Act::CalidadSet(ExpField::Deband, 3));
        a.act(Act::CalidadSet(ExpField::Grain, 2));
    });
    ok(
        "deband y grano",
        prop("deband") == "yes"
            && prop("deband-iterations") == "2"
            && prop("deband-threshold").starts_with("64")
            && prop("deband-range").starts_with("20")
            && prop("deband-grain").starts_with("48"),
        format!(
            "{} {} {} {} {}",
            prop("deband"),
            prop("deband-iterations"),
            prop("deband-threshold"),
            prop("deband-range"),
            prop("deband-grain")
        ),
    );

    app::with(|a| a.act(Act::CalidadProfile(1)));
    app::with(|a| {
        a.player.exp_perf_level = 1;
        a.player.apply();
    });
    let sh = prop("glsl-shaders");
    ok(
        "protección reduce detalle",
        sh.contains("cas_suave.glsl")
            && !sh.contains("cas_normal.glsl")
            && is!(
                |a| a.player.perf_reduction_field() == Some(ExpField::Detail)
                    && a.player.exp_effective()[ExpField::Detail.index()] == 1
            ),
        sh,
    );
    app::with(|a| {
        a.player.exp_perf_level = 0;
        a.player.apply();
    });
    ok(
        "reducción se restaura",
        prop("glsl-shaders").contains("cas_normal.glsl"),
        prop("glsl-shaders"),
    );

    // El vídeo de prueba puede haber terminado; se reinicia para comparar en reproducción activa.
    let pequeno = data.join("Pequeno.mp4");
    app::with(|a| a.player.open(vec![pequeno.to_string_lossy().into()]));
    ok(
        "vídeo reiniciado antes de comparar",
        wait(5000, |a| {
            a.player.loaded
                && a.player.time > 0.1
                && a.player
                    .current()
                    .is_some_and(|p| p.ends_with("Pequeno.mp4"))
        }),
        "",
    );

    // Con todas las mejoras activas, comparar divide la imagen sin tocar el motor principal.
    app::with(|a| {
        for (f, v) in [
            (ExpField::Scale, 2),
            (ExpField::Detail, 3),
            (ExpField::Light, 2),
            (ExpField::Motion, 3),
            (ExpField::Hdr, 3),
            (ExpField::Deband, 3),
            (ExpField::Grain, 2),
            (ExpField::Audio, 3),
        ] {
            a.act(Act::CalidadSet(f, v));
        }
    });
    app::pump(300);
    let activo = prop("glsl-shaders");
    ok(
        "todo activo antes de comparar",
        activo.contains("fsr.glsl")
            && activo.contains("cas_fuerte.glsl")
            && activo.contains("luz_noche.glsl")
            && prop("interpolation") == "yes"
            && prop("deband") == "yes"
            && prop("af").contains("alimiter")
            && prop("inverse-tone-mapping") == "yes",
        format!(
            "shaders={activo} interp={} deband={} af={}",
            prop("interpolation"),
            prop("deband"),
            prop("af")
        ),
    );
    let subs_before = prop("sub-visibility");
    let dialogo = app::with(|a| {
        let h = a.calidad.as_ref().unwrap().w.h;
        (h, unsafe { IsWindowVisible(h).as_bool() })
    });
    let at = app::with(|a| {
        let q = a.calidad.as_ref().unwrap();
        let (rr, _) =
            q.w.hits
                .iter()
                .find(|(_, x)| *x == Act::CalidadCompare)
                .unwrap();
        let k = unsafe { GetDpiForWindow(q.w.h) } as f32 / 96.0;
        (
            q.w.h.0 as isize,
            ((rr.x + rr.w / 2.0) * k) as i32,
            ((rr.y + rr.h / 2.0) * k) as i32,
        )
    });
    app::with(|a| {
        a.mouse(at.0, Mouse::Down, at.1, at.2);
        a.mouse(at.0, Mouse::Up, at.1, at.2)
    });
    ok(
        "comparar abre la vista dividida",
        wait(7000, |a| a.compare_ready())
            && is!(|a| a.player.exp_compare && a.compare_hwnd().is_some())
            && dialogo.1
            && !unsafe { IsWindowVisible(dialogo.0).as_bool() },
        format!("lista={}", app::with(|a| a.compare_ready())),
    );
    let raw = app::with(|a| a.compare_hwnd().unwrap());
    let (client, origin, raw_rect) = app::with(|a| {
        let (cw, ch) = win::client(a.main.h);
        let mut o = POINT::default();
        unsafe {
            let _ = ClientToScreen(a.main.h, &mut o);
        }
        ((cw, ch), o, win::window_rect(raw))
    });
    let (rw, rh) = (
        raw_rect.right - raw_rect.left,
        raw_rect.bottom - raw_rect.top,
    );
    ok(
        "el original ocupa la mitad izquierda",
        raw_rect.left == origin.x
            && raw_rect.top == origin.y
            && (rw - client.0 / 2).abs() <= 1
            && (rh - client.1).abs() <= 1
            && unsafe { IsWindowVisible(raw).as_bool() },
        format!(
            "{raw_rect:?} cliente={client:?} origen=({}, {})",
            origin.x, origin.y
        ),
    );
    let aspect = app::with(|a| {
        a.compare_property("video-aspect-override")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
    });
    ok(
        "el original llena su mitad con el aspecto del vídeo completo",
        (aspect - 2.0 * rw as f64 / rh as f64).abs() < 0.01,
        format!(
            "aspecto={aspect:.5} ventana_raw={:.5}",
            rw as f64 / rh as f64
        ),
    );
    let sh = prop("glsl-shaders");
    ok(
        "comparar mantiene todas las mejoras encendidas",
        is!(|a| a.player.exp_compare && a.player.exp_effective() == a.player.settings.exp_values())
            && sh.contains("fsr.glsl")
            && sh.contains("cas_fuerte.glsl")
            && sh.contains("luz_noche.glsl")
            && prop("interpolation") == "yes"
            && prop("deband") == "yes"
            && prop("af").contains("alimiter")
            && prop("inverse-tone-mapping") == "yes"
            && prop("sub-visibility") == "no",
        format!(
            "shaders={sh} interp={} deband={} af={} sub={:?}",
            prop("interpolation"),
            prop("deband"),
            prop("af"),
            prop("sub-visibility")
        ),
    );
    ok(
        "el motor original no aplica mejoras",
        is!(|a| a
            .compare_property("glsl-shaders")
            .unwrap_or_default()
            .is_empty()
            && a.compare_property("deband").as_deref() == Some("no")
            && a.compare_property("interpolation").as_deref() == Some("no"))
            && app::with(|a| {
                a.compare_property("video-crop")
                    .unwrap_or_default()
                    .starts_with("320x360")
            }),
        format!(
            "{:?}",
            app::with(|a| (
                a.compare_property("glsl-shaders"),
                a.compare_property("video-crop")
            ))
        ),
    );
    let t0 = time();
    let playing = wait(3000, |a| {
        let (main, raw) = (a.player.time, a.compare_time());
        main > t0 + 0.25 && raw > 0.5 && (raw - main).abs() < 0.6
    });
    let t1 = time();
    let rt = app::with(|a| a.compare_time());
    ok(
        "la comparación sigue reproduciéndose y sincronizada",
        playing,
        format!("principal={t1:.2} original={rt:.2} desde={t0:.2}"),
    );
    app::pump(300);
    ok(
        "la comparación sigue activa al soltar el botón",
        is!(|a| a.player.exp_compare && a.compare_ready() && a.compare_hwnd().is_some()),
        "",
    );
    let over = app::with(|a| {
        let h = a.over.h.0 as isize;
        let k = unsafe { GetDpiForWindow(a.over.h) } as f32 / 96.0;
        let hit = |act: Act| {
            a.over.hits.iter().find(|(_, x)| *x == act).map(|(rr, _)| {
                (
                    ((rr.x + rr.w / 2.0) * k) as i32,
                    ((rr.y + rr.h / 2.0) * k) as i32,
                )
            })
        };
        let toggle = hit(Act::CalidadCompare);
        let (cw, ch) = win::client(a.over.h);
        (h, toggle, (cw / 2, ch - 90))
    });
    let (toggle, empty) = (over.1, over.2);
    ok(
        "la vista dividida muestra el interruptor superior",
        toggle.is_some(),
        "",
    );
    let (tx, ty) = toggle.unwrap_or((0, 0));
    app::with(|a| {
        a.mouse(over.0, Mouse::Move, empty.0, empty.1);
        a.mouse(over.0, Mouse::Down, empty.0, empty.1);
        a.mouse(over.0, Mouse::Up, empty.0, empty.1);
    });
    app::pump(120);
    ok(
        "un clic fuera del interruptor no cierra la comparación",
        is!(|a| a.player.exp_compare && a.compare_hwnd().is_some()),
        "",
    );
    app::with(|a| {
        a.mouse(over.0, Mouse::Move, tx, ty);
        a.mouse(over.0, Mouse::Down, tx, ty);
        a.mouse(over.0, Mouse::Up, tx, ty);
    });
    app::pump(150);
    let sh = prop("glsl-shaders");
    ok(
        "pulsar otra vez el interruptor restaura el diálogo sin apagar las mejoras",
        is!(|a| !a.player.exp_compare
            && a.compare_hwnd().is_none()
            && a.calidad
                .as_ref()
                .is_some_and(|q| unsafe { IsWindowVisible(q.w.h).as_bool() }))
            && !unsafe { IsWindow(raw).as_bool() }
            && sh.contains("fsr.glsl")
            && sh.contains("cas_fuerte.glsl")
            && sh.contains("luz_noche.glsl")
            && prop("interpolation") == "yes"
            && prop("deband") == "yes"
            && prop("af").contains("alimiter")
            && prop("inverse-tone-mapping") == "yes"
            && prop("sub-visibility") == subs_before,
        format!(
            "shaders={sh} interp={} deband={} sub={:?} antes={subs_before:?}",
            prop("interpolation"),
            prop("deband"),
            prop("sub-visibility")
        ),
    );

    key(VK_ESCAPE, false);
    ok(
        "diálogo Calidad cierra con Esc",
        is!(|a| a.calidad.is_none()),
        "",
    );
    key(VK_APPS, false);
    let etiquetas: Vec<String> = app::with(|a| {
        a.popups
            .first()
            .map(|p| p.items.iter().map(|i| i.label.clone()).collect())
            .unwrap_or_default()
    });
    let menu_exp = is!(|a| a.popups.len() == 1)
        && etiquetas.iter().any(|x| x == "Calidad experimental")
        && !etiquetas.iter().any(|x| x == "Mejoras");
    ok("menú reemplaza Mejoras", menu_exp, format!("{etiquetas:?}"));
    let submenu: Vec<String> = app::with(|a| {
        a.popups
            .first()
            .and_then(|p| p.items.iter().find(|i| i.label == "Calidad experimental"))
            .map(|i| i.sub.iter().map(|s| s.label.clone()).collect())
            .unwrap_or_default()
    });
    ok(
        "submenú de perfiles",
        submenu.iter().any(|x| x == "Abrir calidad…")
            && EXP_PROFILES.iter().all(|p| submenu.iter().any(|x| x == p)),
        format!("{submenu:?}"),
    );
    key(VK_ESCAPE, false);
    app::with(|a| a.act(Act::CalidadProfile(0)));
    ok(
        "perfil Natural desde comando",
        is!(|a| a.player.settings.exp_profile() == Some(0)
            && a.player.settings.exp_values() == [0; 8])
            && prop("glsl-shaders").is_empty()
            && prop("af").is_empty()
            && prop("deband") == "no"
            && prop("interpolation") == "no"
            && prop("inverse-tone-mapping") == "no",
        format!(
            "shaders={:?} af={:?} deband={:?} interp={:?} hdr={:?}",
            prop("glsl-shaders"),
            prop("af"),
            prop("deband"),
            prop("interpolation"),
            prop("inverse-tone-mapping")
        ),
    );

    app::with(|a| a.edit(|s| s.exp_perf_guard = true));
    ok(
        "protección automática reactivada",
        is!(|a| a.player.settings.exp_perf_guard),
        "",
    );

    key(VK_S, true);
    click(false, Act::Tab(5));
    click(false, Act::Experimental);
    click(false, Act::Accept);
    let sh = prop("glsl-shaders");
    let clasico = is!(|a| !a.player.settings.experimental
        && a.player.settings.detail
        && a.player.settings.light
        && a.player.settings.smooth
        && a.player.settings.auto_hdr
        && a.player.settings.audio_boost)
        && sh.contains("detalle.glsl")
        && !sh.contains("fsr.glsl")
        && !sh.contains("cas_")
        && prop("gamma").starts_with('8')
        && prop("contrast").starts_with('4')
        && prop("af").contains("dynaudnorm")
        && !prop("af").contains("alimiter")
        && prop("deband") == "yes"
        && prop("scale") == "lanczos"
        && prop("scale-antiring").starts_with("0.0")
        && prop("video-sync") == "display-resample"
        && prop("interpolation") == "yes"
        && prop("inverse-tone-mapping") == "yes"
        && prop("target-peak") == "auto";
    ok(
        "modo clásico vuelve tal cual",
        clasico,
        format!(
            "shaders={sh} gamma={} contrast={} af={} deband={} sync={} hdr={} peak={}",
            prop("gamma"),
            prop("contrast"),
            prop("af"),
            prop("deband"),
            prop("video-sync"),
            prop("inverse-tone-mapping"),
            prop("target-peak")
        ),
    );
    let guardado = Settings::load();
    ok(
        "ajustes clásicos y experimentales separados",
        !guardado.experimental
            && guardado.exp_migrated
            && guardado.exp_values() == [0; 8]
            && guardado.detail
            && guardado.light
            && guardado.smooth
            && guardado.auto_hdr
            && guardado.audio_boost,
        format!("{:?}", guardado.exp_values()),
    );
    key(VK_S, true);
    click(false, Act::Tab(5));
    click(false, Act::Experimental);
    click(false, Act::Accept);
    ok(
        "reapertura conserva ajustes experimentales",
        is!(|a| a.player.settings.experimental
            && a.player.settings.exp_profile() == Some(0)
            && a.player.settings.exp_values() == [0; 8]),
        "",
    );
    key(VK_S, true);
    click(false, Act::Tab(5));
    click(false, Act::Experimental);
    click(false, Act::Accept);
    ok(
        "vuelve a quedar en modo clásico",
        is!(|a| !a.player.settings.experimental),
        "",
    );

    if let Some(out) = std::env::var_os("VIBEPLAYER_CAPTURAS").map(PathBuf::from) {
        let _ = std::fs::create_dir_all(&out);
        let save = |h, n: &str| {
            app::pump(500);
            shot(h, &out.join(format!("{n}.bmp")));
        };
        let main = app::with(|a| a.main.h);
        unsafe {
            let _ = SetWindowPos(
                main,
                HWND_TOPMOST,
                200,
                150,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        app::pump(700);
        key(VK_S, true);
        click(false, Act::Tab(5));
        let c = app::with(|a| a.config.as_ref().unwrap().w.h);
        save(c, "h-exp-config-off");
        click(false, Act::Experimental);
        save(c, "i-exp-config-on");
        click(false, Act::Accept);
        app::with(|a| a.act(Act::Boosts));
        app::with(|a| a.act(Act::CalidadProfile(1)));
        let q = app::with(|a| a.calidad.as_ref().unwrap().w.h);
        save(main, "j-exp-calidad");
        save(q, "k-exp-dialogo");
        app::with(|a| a.edit(|s| s.bitstream = true));
        app::with(|a| {
            a.player.exp_perf_level = 1;
            a.player.apply();
        });
        save(main, "l-exp-avisos");
        save(q, "m-exp-avisos-dialogo");
        app::with(|a| a.edit(|s| s.bitstream = false));
        app::with(|a| {
            a.player.exp_perf_level = 0;
            a.player.apply();
        });
        let at = app::with(|a| {
            let q = a.calidad.as_ref().unwrap();
            let (rr, _) =
                q.w.hits
                    .iter()
                    .find(|(_, x)| *x == Act::CalidadCompare)
                    .unwrap();
            let k = unsafe { GetDpiForWindow(q.w.h) } as f32 / 96.0;
            (
                q.w.h.0 as isize,
                ((rr.x + rr.w / 2.0) * k) as i32,
                ((rr.y + rr.h / 2.0) * k) as i32,
            )
        });
        app::with(|a| {
            a.mouse(at.0, Mouse::Down, at.1, at.2);
            a.mouse(at.0, Mouse::Up, at.1, at.2)
        });
        wait(5000, |a| a.compare_ready());
        app::pump(700);
        save(main, "n-exp-comparar");
        click(true, Act::CalidadCompare);
        app::pump(500);
        key(VK_ESCAPE, false);
        key(VK_APPS, false);
        app::pump(300);
        save(main, "o-exp-menu");
        key(VK_ESCAPE, false);
        key(VK_S, true);
        click(false, Act::Tab(1));
        let c = app::with(|a| a.config.as_ref().unwrap().w.h);
        save(c, "p-exp-config-video");
        click(false, Act::Cancel);
        key(VK_S, true);
        click(false, Act::Tab(5));
        click(false, Act::Experimental);
        click(false, Act::Accept);
    }

    app::with(|a| a.quit());
    ok("guarda al salir", data.join("settings.json").exists(), "");
    println!("fallos: {}", BAD.get());
    app::shutdown();
    std::process::exit(BAD.get().min(1) as i32);
}
