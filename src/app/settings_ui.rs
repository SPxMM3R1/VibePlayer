//! Página de configuración: modelo de filas y dibujo.
use super::overlay::{check, track};
use super::*;

pub(crate) type Get<T> = fn(&mut Settings) -> &mut T;
pub(crate) enum Row {
    Head(&'static str),
    Check(&'static str, Get<bool>),
    Pick(&'static str, Vec<&'static str>, Get<String>),
    Delay(Get<i32>),
    Folder,
    Update,
    Types,
    Associate,
    Note(&'static str),
}

pub(crate) fn page(tab: usize, experimental: bool) -> [Vec<Row>; 2] {
    use Row::*;
    match tab {
        0 => [
            vec![
                Head("Apariencia"),
                Pick("Fuente de la aplicación", settings::FONTS.to_vec(), |s| {
                    &mut s.ui_font
                }),
                Head("Configuración general"),
                Check("Siempre visible", |s| &mut s.on_top),
                Check("Iniciar la aplicación en pantalla completa", |s| {
                    &mut s.app_fullscreen
                }),
                Head("Capturar fotograma"),
                Folder,
            ],
            vec![
                Head("Reproducir"),
                Check("Pasar solo al siguiente video", |s| &mut s.auto_next),
                Check("Reanudar donde quedó", |s| &mut s.resume),
                Check("Iniciar la reproducción en pantalla completa", |s| {
                    &mut s.play_fullscreen
                }),
                Check("Búsqueda exacta (más lenta)", |s| &mut s.exact_seek),
                Pick("Paso para adelantar", vec!["5 s", "10 s", "30 s"], |s| {
                    &mut s.step
                }),
                Head("Actualizaciones"),
                Check("Actualizar al cerrar la aplicación", |s| {
                    &mut s.auto_update
                }),
                Update,
            ],
        ],
        1 => [
            vec![
                Head("Aceleración de hardware"),
                Pick(
                    "Decodificador",
                    player::DECODERS.iter().map(|d| d.0).collect(),
                    |s| &mut s.decoder,
                ),
                Head("Desentrelazar"),
                Pick("Modo", vec!["Auto", "Desactivar"], |s| &mut s.deinterlace),
            ],
            {
                let mut right = vec![
                    Head("Proyección"),
                    Pick(
                        "Formato de imagen",
                        vec!["Original", "16:9", "4:3", "2.35:1"],
                        |s| &mut s.aspect,
                    ),
                ];
                if !experimental {
                    right.push(Head("HDR"));
                    right.push(Check("Llevar videos normales a HDR", |s| &mut s.auto_hdr));
                }
                right
            },
        ],
        2 => [
            vec![
                Head("Configuración general"),
                Pick(
                    "Altavoces",
                    vec!["Automático", "Estéreo", "5.1", "7.1"],
                    |s| &mut s.channels,
                ),
                Check("Enviar audio original por HDMI o S/PDIF", |s| {
                    &mut s.bitstream
                }),
            ],
            vec![
                Head("Sincronización de labios"),
                Delay(|s| &mut s.audio_delay),
            ],
        ],
        4 => [
            vec![Head("Videos que abrirá VibePlayer"), Types],
            vec![
                Head("Aplicación predeterminada"),
                Note("Windows pide que lo confirmes tú: el botón registra los"),
                Note("formatos marcados y abre su página. Allí pulsa «Establecer"),
                Note("predeterminado» o elige VibePlayer en cada formato."),
                Associate,
            ],
        ],
        3 => {
            let mut fonts = vec!["Agency FB"];
            fonts.extend(settings::FONTS.iter().filter(|f| !f.contains("WinUI")));
            fonts.extend(["Segoe UI", "Bahnschrift", "Arial", "Verdana"]);
            [
                vec![
                    Head("Opciones de subtítulos"),
                    Pick("Fuente", fonts, |s| &mut s.sub_font),
                    Pick(
                        "Tamaño de fuente",
                        vec!["Pequeño", "Normal", "Grande"],
                        |s| &mut s.sub_size,
                    ),
                    Pick(
                        "Color de fuente",
                        vec!["Amarillo", "Blanco", "Celeste"],
                        |s| &mut s.sub_color,
                    ),
                    Pick(
                        "Codificación",
                        vec!["Automática", "UTF-8", "Europa occidental"],
                        |s| &mut s.sub_codepage,
                    ),
                    Check("Cargar subtítulos del mismo nombre", |s| &mut s.sub_auto),
                ],
                vec![
                    Head("Sincronización de los subtítulos"),
                    Delay(|s| &mut s.sub_delay),
                ],
            ]
        }
        5 => [vec![], vec![]],
        _ => [vec![], vec![]],
    }
}

pub(crate) struct Look<'a> {
    pub(crate) tab: usize,
    pub(crate) focus: Option<Act>,
    pub(crate) update: (String, &'static str),
    pub(crate) defaults: &'a [bool],
}

fn row_height(row: &Row) -> f32 {
    match row {
        Row::Head(_) => 43.0,
        Row::Check(..) | Row::Pick(..) => 35.0,
        Row::Folder | Row::Update => 38.0,
        Row::Delay(_) => 76.0,
        Row::Types => 5.0 * 41.0 + 44.0,
        Row::Associate => 46.0,
        Row::Note(_) => 19.0,
    }
}

fn text_lines(g: &Gfx, text: &str, size: f32, bold: bool, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if g.text_width(&cand, size, bold) <= width || cur.is_empty() {
            cur = cand;
        } else {
            lines.push(cur);
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn text_block(g: &Gfx, text: &str, x: f32, mut y: f32, w: f32, color: u32) -> f32 {
    for line in text_lines(g, text, 12.5, false, w) {
        g.text(&line, r(x, y, w, 18.0), 12.5, false, Align::Left, color);
        y += 18.0;
    }
    y
}

fn exp_switch(g: &Gfx, a: R, on: bool, hover: bool, focus: bool) {
    let b = r(a.x + a.w - 40.0, a.y + (a.h - 23.0) / 2.0, 40.0, 23.0);
    g.pill(
        b,
        11.5,
        if on {
            ACCENT
        } else if hover {
            0x47FFFFFF
        } else {
            0x30FFFFFF
        },
    );
    g.circle(
        if on { b.x + 28.5 } else { b.x + 11.5 },
        b.y + 11.5,
        8.5,
        Paint::Fill,
        0xFFFFFFFF,
    );
    if focus {
        g.outline(r(b.x - 3.0, b.y - 3.0, 46.0, 29.0), 14.5, 1.5, INK);
    }
}

/// Tarjetas de la pestaña Experimental. Mantiene el mismo lenguaje que el resto de Configuración.
fn experimental_tab(
    g: &Gfx,
    s: &Settings,
    hover: Option<Act>,
    focus: Option<Act>,
    hits: &mut Vec<(R, Act)>,
) {
    let (ink, soft, green, amber) = (0xFFF5F4F7u32, 0xFFC3BFCBu32, 0xFF4CE0A5u32, 0xFFFFD166u32);
    let cards = [
        r(26.0, 146.0, 407.0, 185.0),
        r(26.0, 354.0, 407.0, 166.0),
        r(447.0, 146.0, 407.0, 185.0),
        r(447.0, 354.0, 407.0, 166.0),
    ];
    for c in cards {
        g.pill(c, 20.0, 0x0FFFFFFF);
    }
    let on = s.experimental;

    // Tarjeta A: interruptor principal.
    let a = cards[0];
    let (ax, ay) = (a.x + 20.0, a.y);
    g.text(
        "Calidad experimental",
        r(ax, ay + 14.0, 240.0, 24.0),
        14.0,
        true,
        Align::Left,
        ink,
    );
    let badge = "EXPERIMENTAL";
    let bw = g.text_width(badge, 9.5, true) + 16.0;
    let br = r(a.x + a.w - 20.0 - bw, ay + 16.0, bw, 20.0);
    g.pill(br, 10.0, 0x1CFFD166);
    g.outline(br, 10.0, 1.0, 0x4DFFD166);
    g.text(badge, br, 9.5, true, Align::Center, amber);
    text_block(
        g,
        "Activa el nuevo motor de mejoras y sustituye el panel y el menú de Mejoras. El modo clásico queda intacto.",
        ax,
        ay + 46.0,
        a.w - 40.0,
        soft,
    );
    let row = r(ax, ay + 118.0, a.w - 40.0, 36.0);
    g.text(
        "Activar mejoras de calidad experimentales",
        r(row.x, row.y, row.w - 50.0, row.h),
        13.0,
        true,
        Align::Left,
        ink,
    );
    exp_switch(
        g,
        row,
        on,
        hover == Some(Act::Experimental),
        focus == Some(Act::Experimental),
    );
    hits.push((row, Act::Experimental));

    // Tarjeta B: qué cambia.
    let b = cards[1];
    let (bx, by) = (b.x + 20.0, b.y);
    g.text(
        if on {
            "Qué se aplica ahora"
        } else {
            "Qué cambia"
        },
        r(bx, by + 14.0, b.w - 40.0, 24.0),
        14.0,
        true,
        Align::Left,
        ink,
    );
    let bullets = if on {
        [
            "Panel y menú de Calidad experimental activos.",
            "Ajustes experimentales guardados por separado.",
            "Mejoras clásicas conservadas tal cual.",
        ]
    } else {
        [
            "El panel Mejoras se sustituye por Calidad experimental.",
            "El menú Mejoras pasa a ofrecer perfiles y ajustes nuevos.",
            "Tus cinco mejoras clásicas se conservan tal cual.",
        ]
    };
    for (i, text) in bullets.iter().enumerate() {
        let y = by + 48.0 + i as f32 * 25.0;
        g.glyph('\u{E73E}', r(bx, y, 12.0, 18.0), 11.0, green);
        g.text(
            text,
            r(bx + 19.0, y, b.w - 59.0, 18.0),
            12.5,
            false,
            Align::Left,
            soft,
        );
    }

    // Tarjeta C: modo clásico o rendimiento.
    let c = cards[2];
    let (cx, cy) = (c.x + 20.0, c.y);
    if on {
        g.text(
            "Rendimiento",
            r(cx, cy + 14.0, c.w - 40.0, 24.0),
            14.0,
            true,
            Align::Left,
            ink,
        );
        let row = r(cx, cy + 46.0, c.w - 40.0, 36.0);
        g.text(
            "Protección de rendimiento",
            r(row.x, row.y, row.w - 50.0, row.h),
            13.0,
            false,
            Align::Left,
            ink,
        );
        exp_switch(
            g,
            row,
            s.exp_perf_guard,
            hover == Some(Act::ExpGuard),
            focus == Some(Act::ExpGuard),
        );
        hits.push((row, Act::ExpGuard));
        text_block(
            g,
            "Si se pierden fotogramas, se reduce temporalmente la mejora más costosa y se avisa en pantalla.",
            cx,
            cy + 92.0,
            c.w - 40.0,
            soft,
        );
    } else {
        g.text(
            "Modo clásico",
            r(cx, cy + 14.0, c.w - 40.0, 24.0),
            14.0,
            true,
            Align::Left,
            ink,
        );
        text_block(
            g,
            "La aplicación sigue exactamente como hasta ahora: mismos interruptores, mismo shader, mismo audio y mismo HDR.",
            cx,
            cy + 46.0,
            c.w - 40.0,
            soft,
        );
        let st = "Activo: mejoras clásicas";
        let sw = g.text_width(st, 11.5, true) + 40.0;
        let sr = r(cx, cy + 128.0, sw, 28.0);
        g.pill(sr, 14.0, 0x174CE0A5);
        g.outline(sr, 14.0, 1.0, 0x334CE0A5);
        g.circle(sr.x + 15.0, sr.y + 14.0, 3.0, Paint::Fill, green);
        g.text(
            st,
            r(sr.x + 24.0, sr.y, sw - 30.0, 28.0),
            11.5,
            true,
            Align::Left,
            green,
        );
    }

    // Tarjeta D: transición.
    let d = cards[3];
    let (dx, dy) = (d.x + 20.0, d.y);
    g.text(
        if on { "Transición" } else { "Al encenderlo" },
        r(dx, dy + 14.0, d.w - 40.0, 24.0),
        14.0,
        true,
        Align::Left,
        ink,
    );
    let first = if on {
        "Al activarlo por primera vez, tus mejoras clásicas activas se trasladan a los ajustes nuevos."
    } else {
        "Los ajustes nuevos se guardan por separado. Al apagar el interruptor vuelves a tus mejoras clásicas tal como estén."
    };
    let second = if on {
        "Al apagarlo, vuelves exactamente a tus mejoras de siempre."
    } else {
        "La primera vez, tus mejoras activas se trasladan a sus equivalentes nuevos."
    };
    let y = text_block(g, first, dx, dy + 46.0, d.w - 40.0, soft) + 8.0;
    text_block(g, second, dx, y, d.w - 40.0, soft);
}

pub(crate) fn draw_config(
    g: &Gfx,
    w: f32,
    h: f32,
    hover: Option<Act>,
    s: &mut Settings,
    look: Look,
) -> Vec<(R, Act)> {
    let mut hits = vec![];
    let Look {
        tab,
        focus,
        update,
        defaults,
    } = look;
    let ring = |a: R, act: Act| {
        if focus == Some(act) {
            g.outline(
                r(a.x - 3.0, a.y - 3.0, a.w + 6.0, a.h + 6.0),
                (a.h / 2.0).min(18.0) + 3.0,
                1.5,
                INK,
            )
        }
    };
    let whole = r(0.0, 0.0, w, h);
    g.pill(whole, 28.0, 0xD91D1B22);
    g.outline(whole, 28.0, 1.0, LINE);
    g.text(
        "Configuración",
        r(26.0, 14.0, 300.0, 38.0),
        19.0,
        true,
        Align::Left,
        INK,
    );
    let tw = (w - 52.0 - 50.0) / TABS.len() as f32;
    for (i, (name, icon)) in TABS.into_iter().enumerate() {
        let (b, act) = (
            r(26.0 + (tw + 10.0) * i as f32, 62.0, tw, 66.0),
            Act::Tab(i),
        );
        g.pill(
            b,
            18.0,
            if i == tab {
                ACCENT
            } else if hover == Some(act) {
                0x2BFFFFFF
            } else {
                0x14FFFFFF
            },
        );
        g.glyph(icon, r(b.x, b.y + 8.0, b.w, 28.0), 20.0, INK);
        g.text(
            name,
            r(b.x, b.y + 37.0, b.w, 20.0),
            13.0,
            i == tab,
            Align::Center,
            INK,
        );
        ring(b, act);
        hits.push((b, act));
    }
    let cw = (w - 52.0 - 14.0) / 2.0;
    if tab == 5 {
        experimental_tab(g, s, hover, focus, &mut hits);
    }
    for (c, rows) in if tab == 5 {
        [vec![], vec![]]
    } else {
        page(tab, s.experimental)
    }
    .into_iter()
    .enumerate()
    {
        let (cx, mut y) = (26.0 + (cw + 14.0) * c as f32, 146.0);
        let (x, iw) = (cx + 20.0, cw - 40.0);
        // Cada título empieza una tarjeta.
        let heads: Vec<usize> = (0..rows.len())
            .filter(|i| matches!(rows[*i], Row::Head(_)))
            .chain([rows.len()])
            .collect();
        let cards: Vec<f32> = heads
            .windows(2)
            .map(|v| rows[v[0]..v[1]].iter().map(row_height).sum::<f32>() + 11.0)
            .collect();
        let mut card = 0;
        for (i, row) in rows.into_iter().enumerate() {
            let act = Act::Row(c, i);
            let (on, foc, high) = (hover == Some(act), focus == Some(act), row_height(&row));
            // Botón al final de la fila, con el texto a la izquierda.
            let mut side = |text: &str, label: &str| {
                let bw = if label.is_empty() {
                    0.0
                } else {
                    g.text_width(label, 13.0, false) + 32.0
                };
                g.text(
                    text,
                    r(x, y, iw - bw - 10.0, 35.0),
                    13.0,
                    false,
                    Align::Left,
                    INK,
                );
                if bw > 0.0 {
                    let a = r(x + iw - bw, y + 2.0, bw, 32.0);
                    flat(g, a, label, on, false);
                    ring(a, act);
                    hits.push((a, act))
                }
            };
            match row {
                Row::Head(t) => {
                    if card > 0 {
                        y += 23.0
                    }
                    g.pill(r(cx, y, cw, cards[card]), 20.0, 0x0FFFFFFF);
                    g.text(t, r(x, y + 12.0, iw, 24.0), 14.0, true, Align::Left, INK);
                    card += 1;
                }
                Row::Check(t, get) => {
                    let a = r(x, y, iw, 35.0);
                    check(g, a, t, *get(s), on, foc);
                    hits.push((a, act))
                }
                Row::Pick(t, _, get) => {
                    g.text(t, r(x, y, iw - 196.0, 35.0), 13.0, false, Align::Left, INK);
                    let a = r(x + iw - 186.0, y + 2.0, 186.0, 31.0);
                    g.pill(a, 15.5, if on { 0x38FFFFFF } else { 0x1FFFFFFF });
                    g.text(
                        get(s),
                        r(a.x + 14.0, a.y, a.w - 44.0, a.h),
                        13.0,
                        false,
                        Align::Left,
                        INK,
                    );
                    g.glyph('\u{E70D}', r(a.x + a.w - 28.0, a.y, 14.0, a.h), 10.0, INK);
                    ring(a, act);
                    hits.push((a, act));
                }
                Row::Delay(get) => {
                    let (v, bar) = (*get(s), Act::Slide(c, i));
                    let a = r(x + 8.0, y, iw - 86.0, 35.0);
                    track(
                        g,
                        a,
                        (v + 2000) as f64 / 4000.0,
                        ACCENT,
                        if hover == Some(bar) || focus == Some(bar) {
                            9.0
                        } else {
                            8.0
                        },
                    );
                    g.text(
                        &format!("{v} ms"),
                        r(x + iw - 70.0, y, 70.0, 35.0),
                        13.0,
                        true,
                        Align::Right,
                        INK,
                    );
                    hits.push((a, bar));
                    let z = r(x, y + 39.0, 112.0, 32.0);
                    flat(g, z, "Restablecer", hover == Some(Act::Zero(c, i)), false);
                    ring(z, Act::Zero(c, i));
                    hits.push((z, Act::Zero(c, i)));
                }
                Row::Types => {
                    let ew = (iw - 24.0) / 4.0;
                    for (n, e) in player::VIDEO.iter().enumerate() {
                        let (a, act) = (
                            r(
                                x + (n % 4) as f32 * (ew + 8.0),
                                y + (n / 4) as f32 * 41.0,
                                ew,
                                33.0,
                            ),
                            Act::Ext(n),
                        );
                        let (on, name, mine) = (
                            s.video_types.iter().any(|t| t == e),
                            e.to_uppercase(),
                            defaults.get(n) == Some(&true),
                        );
                        g.pill(
                            a,
                            16.5,
                            if on {
                                ACCENT
                            } else if hover == Some(act) {
                                0x2BFFFFFF
                            } else {
                                0x17FFFFFF
                            },
                        );
                        let nw = g.text_width(&name, 13.0, on);
                        let mut at = a.x
                            + (a.w
                                - nw
                                - if on { 16.0 } else { 0.0 }
                                - if mine { 11.0 } else { 0.0 })
                                / 2.0;
                        if on {
                            g.glyph('\u{E73E}', r(at, a.y, 11.0, a.h), 11.0, INK);
                            at += 16.0
                        }
                        g.text(&name, r(at, a.y, nw, a.h), 13.0, on, Align::Left, INK);
                        if mine {
                            g.circle(at + nw + 7.0, a.y + a.h / 2.0, 2.8, Paint::Fill, 0xFFFFFFFF)
                        }
                        ring(a, act);
                        hits.push((a, act));
                    }
                    let a = r(x, y + 5.0 * 41.0 + 4.0, 132.0, 32.0);
                    flat(
                        g,
                        a,
                        if s.video_types.len() < player::VIDEO.len() {
                            "Marcar todos"
                        } else {
                            "Desmarcar todos"
                        },
                        hover == Some(Act::AllExt),
                        false,
                    );
                    ring(a, Act::AllExt);
                    hits.push((a, Act::AllExt));
                    g.circle(a.x + a.w + 17.0, a.y + 16.0, 2.8, Paint::Fill, 0xFFFFFFFF);
                    g.text(
                        "ya se abre con VibePlayer",
                        r(a.x + a.w + 27.0, a.y, 200.0, 32.0),
                        12.0,
                        false,
                        Align::Left,
                        SOFT,
                    );
                }
                Row::Associate => {
                    let a = r(x, y + 9.0, iw, 34.0);
                    flat(
                        g,
                        a,
                        "Usar VibePlayer para los marcados",
                        hover == Some(Act::Associate),
                        true,
                    );
                    ring(a, Act::Associate);
                    hits.push((a, Act::Associate));
                }
                Row::Note(t) => g.text(t, r(x, y, iw, 19.0), 12.0, false, Align::Left, SOFT),
                Row::Update => side(&update.0, update.1),
                Row::Folder => side(&s.capture_folder, "Cambiar…"),
            }
            y += high;
        }
    }
    for (i, (t, a)) in [("Cancelar", Act::Cancel), ("Aceptar", Act::Accept)]
        .into_iter()
        .enumerate()
    {
        let b = r(w - 26.0 - 206.0 + 108.0 * i as f32, h - 54.0, 98.0, 36.0);
        flat(g, b, t, hover == Some(a), i == 1);
        ring(b, a);
        hits.push((b, a));
    }
    let x = r(w - 58.0, 17.0, 32.0, 32.0);
    g.pill(
        x,
        16.0,
        if hover == Some(Act::Cancel) {
            0x33FFFFFF
        } else {
            0x1FFFFFFF
        },
    );
    g.glyph('\u{E8BB}', x, 11.0, INK);
    hits.insert(0, (x, Act::Cancel));
    hits
}

fn flat(g: &Gfx, a: R, t: &str, hover: bool, main: bool) {
    g.pill(
        a,
        a.h / 2.0,
        match (main, hover) {
            (true, false) => ACCENT,
            (true, true) => 0xFFFF5C86,
            (_, true) => 0x3DFFFFFF,
            _ => 0x1FFFFFFF,
        },
    );
    g.text(
        t,
        r(a.x + 8.0, a.y, a.w - 16.0, a.h),
        13.0,
        main,
        Align::Center,
        INK,
    );
}

impl App {
    pub(crate) fn refresh_defaults(&mut self) {
        self.defaults = assoc::current();
        if let Some(c) = &mut self.config {
            c.w.dirty = true
        }
    }

    pub fn open_config(&mut self) {
        if self.config.is_some() || self.calidad.is_some() {
            return;
        }
        let (r, k, work) = (
            win::window_rect(self.main.h),
            self.main.scale,
            win::monitor(self.main.h).1,
        );
        // La misma medida para todas las secciones.
        let (w, h) = ((880.0 * k) as i32, (596.0 * k) as i32);
        let y = ((r.top + r.bottom - h) / 2)
            .min(work.bottom - h)
            .max(work.top);
        let x = if self.opts.at.is_some() {
            (r.left + r.right - w) / 2
        } else {
            ((r.left + r.right - w) / 2)
                .min(work.right - w)
                .max(work.left)
        };
        let Ok(h) = create(
            WS_EX_NOREDIRECTIONBITMAP | test_ex(),
            WS_POPUP,
            CLASS,
            "Configuración de VibePlayer",
            RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            self.focus_window(),
        ) else {
            return;
        };
        CONFIG.set(id(h));
        self.config = Some(Config {
            w: self.glazed(h, 28.0),
            tab: 0,
            old: self.player.settings.clone(),
            focus: None,
        });
        self.refresh_defaults();
        self.redraw();
        unsafe {
            let _ = ShowWindow(
                h,
                if self.opts.activate {
                    SW_SHOW
                } else {
                    SW_SHOWNOACTIVATE
                },
            );
        }
    }

    pub fn close_config(&mut self, accept: bool) {
        self.close_popups(0);
        let Some(c) = self.config.take() else { return };
        CONFIG.set(0);
        let (h, old) = (c.w.h, c.old);
        drop(c.w);
        if accept {
            if self.player.settings.experimental && !self.player.settings.exp_migrated {
                self.player.settings.migrate_legacy_exp();
                self.player.exp_perf_level = 0;
                self.perf_last = None;
                self.perf_good = 0;
            }
            self.player.apply();
            self.player.settings.save()
        } else {
            self.edit(|s| {
                *s = Settings {
                    volume: s.volume,
                    window_width: s.window_width,
                    window_height: s.window_height,
                    maximized: s.maximized,
                    ..old
                }
            })
        }
        unsafe {
            if self.opts.activate {
                let _ = SetForegroundWindow(self.focus_window());
            }
            let _ = DestroyWindow(h);
        }
    }

    pub(crate) fn delay(&mut self, c: usize, i: usize, ms: i32) {
        let tab = self.config.as_ref().map_or(0, |c| c.tab);
        if let Row::Delay(get) = page(tab, self.player.settings.experimental)[c][i] {
            self.edit(|s| *get(s) = ms.clamp(-2000, 2000))
        }
    }

    pub(crate) fn row(&mut self, col: usize, i: usize) {
        let Some(c) = &self.config else { return };
        let experimental = self.player.settings.experimental;
        match &page(c.tab, experimental)[col][i] {
            Row::Check(_, get) => self.edit(|s| {
                let v = get(s);
                *v = !*v
            }),
            Row::Folder => self.ask(Ask::Folder),
            Row::Update => self.update_click(),
            Row::Pick(_, options, get) => {
                let Some((a, _)) = c.w.hits.iter().find(|h| h.1 == Act::Row(col, i)).copied()
                else {
                    return;
                };
                let (wr, k) = (win::window_rect(c.w.h), c.w.scale);
                let now = get(&mut self.player.settings).clone();
                let items = options
                    .iter()
                    .map(|o| Item {
                        checked: *o == now,
                        ..item(o, "", true, Cmd::Pick(col, i, o.to_string()))
                    })
                    .collect();
                self.popup(
                    items,
                    wr.left + (a.x * k) as i32,
                    wr.top + ((a.y + a.h + 4.0) * k) as i32,
                    a.w,
                    true,
                );
            }
            _ => {}
        }
    }

    pub(crate) fn config_key(&mut self, k: VIRTUAL_KEY) {
        let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
        let Some(c) = &mut self.config else { return };
        let all: Vec<Act> =
            c.w.hits
                .iter()
                .map(|h| h.1)
                .filter(|a| *a != Act::Nothing)
                .collect();
        let now = c.focus.and_then(|f| all.iter().position(|a| *a == f));
        match k {
            VK_ESCAPE => self.close_config(false),
            VK_TAB if !all.is_empty() => {
                c.focus = Some(
                    all[match (now, back) {
                        (None, false) => 0,
                        (None, true) => all.len() - 1,
                        (Some(i), false) => (i + 1) % all.len(),
                        (Some(i), true) => (i + all.len() - 1) % all.len(),
                    }],
                );
                c.w.dirty = true;
            }
            VK_SPACE | VK_RETURN => match c.focus {
                Some(a) => self.act(a),
                None if k == VK_RETURN => self.close_config(true),
                _ => {}
            },
            VK_LEFT | VK_RIGHT => {
                if let Some(Act::Slide(col, i)) = c.focus {
                    if let Row::Delay(get) = page(c.tab, self.player.settings.experimental)[col][i]
                    {
                        let v = *get(&mut self.player.settings);
                        self.delay(col, i, v + if k == VK_LEFT { -50 } else { 50 })
                    }
                }
            }
            _ => {}
        }
    }
}
