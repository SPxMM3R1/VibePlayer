//! Prueba completa con videos generados. Necesita Windows, ffmpeg y libmpv-2.dll en recursos/native.
//!   $env:VIBEPLAYER_PRUEBAS = "1"; cargo test --release
//! La ventana se abre fuera de la pantalla y no toma el foco. Con VIBEPLAYER_CAPTURAS=carpeta, además
//! se muestra unos segundos y guarda imágenes.
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    process::Command,
};
use vibeplayer::{
    app::{self, Act, Mouse, Options},
    player::Notice,
    settings::{Settings, FONTS},
    win,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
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
    let jobs: Vec<_> = (1..=2)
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
        for i in 0..5 {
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
    app::with(|a| a.quit());
    ok("guarda al salir", data.join("settings.json").exists(), "");
    println!("fallos: {}", BAD.get());
    app::shutdown();
    std::process::exit(BAD.get().min(1) as i32);
}
