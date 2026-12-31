//! Diálogo «Calidad experimental»: perfiles, controles y comparación temporal.
use super::*;
use crate::settings::{ExpField, EXP_PROFILES};

pub(crate) const CALIDAD_W: f32 = 940.0;
pub(crate) const CALIDAD_H: f32 = 630.0;

pub struct CalidadDialog {
    pub w: Win,
}

pub(crate) struct CalidadView {
    pub settings: Settings,
    pub effective: [u8; 8],
    pub profile: Option<usize>,
    pub hdr_on: bool,
    pub compare: bool,
    pub perf_field: Option<ExpField>,
    pub perf_guard: bool,
}

impl CalidadView {
    pub(crate) fn from(p: &Player) -> Self {
        CalidadView {
            settings: p.settings.clone(),
            effective: p.exp_effective(),
            profile: p.settings.exp_profile(),
            hdr_on: p.hdr_output(),
            compare: p.exp_compare,
            perf_field: p.perf_reduction_field(),
            perf_guard: p.settings.exp_perf_guard,
        }
    }
}

impl App {
    pub(crate) fn open_calidad(&mut self) {
        if self.calidad.is_some() || self.config.is_some() || self.url.is_some() {
            return;
        }
        self.close_popups(0);
        self.open = Open::None;
        let (r, k, work) = (
            win::window_rect(self.main.h),
            self.main.scale,
            win::monitor(self.main.h).1,
        );
        let (w, h) = ((CALIDAD_W * k) as i32, (CALIDAD_H * k) as i32);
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
        let Ok(hwnd) = create(
            WS_EX_NOREDIRECTIONBITMAP | test_ex(),
            WS_POPUP,
            CLASS,
            "Calidad experimental",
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
        CALIDAD.set(id(hwnd));
        self.player.exp_compare = false;
        self.calidad = Some(CalidadDialog {
            w: self.glazed(hwnd, 30.0),
        });
        self.over.dirty = true;
        self.redraw();
        unsafe {
            let _ = ShowWindow(
                hwnd,
                if self.opts.activate {
                    SW_SHOW
                } else {
                    SW_SHOWNOACTIVATE
                },
            );
            if self.opts.activate {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    pub(crate) fn close_calidad(&mut self) {
        let Some(q) = self.calidad.take() else { return };
        CALIDAD.set(0);
        if self.player.exp_compare {
            self.player.exp_compare = false;
            self.player.apply();
        }
        unsafe {
            let _ = ReleaseCapture();
        }
        let h = q.w.h;
        drop(q.w);
        unsafe {
            let _ = DestroyWindow(h);
            if self.opts.activate {
                let _ = SetForegroundWindow(self.focus_window());
            }
        }
        self.over.dirty = true;
        self.sync();
    }

    /// Activa o desactiva la comparación temporal sin mejoras.
    pub(crate) fn cal_compare(&mut self, on: bool) {
        if self.calidad.is_none() && on {
            return;
        }
        if self.player.exp_compare == on {
            return;
        }
        self.player.exp_compare = on;
        self.player.apply();
        if !on {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if let Some(q) = &mut self.calidad {
            q.w.dirty = true;
        }
        self.over.dirty = true;
    }

    pub(crate) fn cal_set_profile(&mut self, i: usize) {
        if i >= EXP_PROFILES.len() {
            return;
        }
        self.player.settings.set_exp_profile(i);
        self.cal_finish_change();
    }

    pub(crate) fn cal_set_field(&mut self, f: ExpField, v: u8) {
        self.player.settings.exp_set(f, v);
        self.cal_finish_change();
    }

    fn cal_finish_change(&mut self) {
        self.player.exp_compare = false;
        self.player.exp_perf_level = 0;
        self.perf_last = None;
        self.perf_good = 0;
        self.player.apply();
        self.player.settings.save();
        if let Some(q) = &mut self.calidad {
            q.w.dirty = true;
        }
        self.over.dirty = true;
        self.sync();
    }

    pub(crate) fn calidad_mouse(&mut self, m: Mouse, px: i32, py: i32) {
        let Some((scale, w, h)) = self
            .calidad
            .as_ref()
            .map(|q| (q.w.scale, q.w.size().0, q.w.size().1))
        else {
            return;
        };
        let (x, y) = (px as f32 / scale, py as f32 / scale);
        let hit = {
            let Some(q) = self.calidad.as_mut() else {
                return;
            };
            let moved = (x - q.w.mouse.0).abs() + (y - q.w.mouse.1).abs() > 0.9;
            q.w.mouse = (x, y);
            if m == Mouse::Move {
                let at = q.w.at(x.min(w - 0.01), y.min(h - 0.01)).map(|h| h.1);
                if moved || q.w.hover != at {
                    q.w.hover = at;
                    q.w.dirty = true;
                }
                return;
            }
            q.w.at(x.min(w - 0.01), y.min(h - 0.01)).map(|h| h.1)
        };
        match m {
            Mouse::Down | Mouse::Double => {
                if hit == Some(Act::CalidadCompare) {
                    if let Some(q) = self.calidad.as_mut() {
                        q.w.pressed = Some(Act::CalidadCompare);
                        q.w.dirty = true;
                        unsafe {
                            SetCapture(q.w.h);
                        }
                    }
                    self.cal_compare(true);
                } else if let Some(a) = hit {
                    if let Some(q) = self.calidad.as_mut() {
                        q.w.pressed = Some(a);
                        q.w.dirty = true;
                        unsafe {
                            SetCapture(q.w.h);
                        }
                    }
                }
            }
            Mouse::Up => {
                let pressed = self.calidad.as_mut().and_then(|q| {
                    let p = q.w.pressed.take();
                    q.w.dirty = true;
                    p
                });
                unsafe {
                    let _ = ReleaseCapture();
                }
                if pressed == Some(Act::CalidadCompare) || self.player.exp_compare {
                    self.cal_compare(false);
                } else if let Some(a) = pressed {
                    if Some(a) == hit {
                        self.act(a);
                    }
                }
            }
            Mouse::Right | Mouse::Move => {}
        }
    }
}

const INK: u32 = 0xFFF5F4F7;
const SOFT: u32 = 0xFFC3BFCB;
const MUTED: u32 = 0xFFA9A4B3;
const DIM: u32 = 0xFF8B8798;
const GREEN: u32 = 0xFF4CE0A5;
const AMBER: u32 = 0xFFFFD166;
const ACCENT: u32 = 0xFFF5386A;
const ROSE: u32 = 0xFFFF7A9C;

fn lines(g: &Gfx, text: &str, size: f32, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if g.text_width(&cand, size, false) <= width || cur.is_empty() {
            cur = cand;
        } else {
            out.push(cur);
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn block(g: &Gfx, text: &str, x: f32, mut y: f32, w: f32, color: u32) -> f32 {
    for line in lines(g, text, 12.0, w) {
        g.text(&line, r(x, y, w, 17.0), 12.0, false, Align::Left, color);
        y += 17.0;
    }
    y
}

fn small_block(g: &Gfx, text: &str, x: f32, mut y: f32, w: f32) -> f32 {
    for line in lines(g, text, 11.5, w) {
        g.text(&line, r(x, y, w, 16.0), 11.5, false, Align::Left, DIM);
        y += 16.0;
    }
    y
}

fn status_dot(g: &Gfx, x: f32, y: f32, color: u32) {
    g.circle(x, y, 3.0, Paint::Fill, color);
}

#[derive(Clone, Copy)]
struct Seg {
    current: u8,
    reduced: bool,
    disabled: bool,
}

fn segmented(
    g: &Gfx,
    right: f32,
    y: f32,
    field: ExpField,
    state: Seg,
    hover: Option<Act>,
    hits: &mut Vec<(R, Act)>,
) {
    let Seg {
        current,
        reduced,
        disabled,
    } = state;
    let opts = field.options();
    let pad = 8.0;
    let widths: Vec<f32> = opts
        .iter()
        .enumerate()
        .map(|(i, o)| g.text_width(o, 11.5, i as u8 == current) + 2.0 * pad)
        .collect();
    let total = widths.iter().sum::<f32>() + 2.0 * (opts.len().saturating_sub(1)) as f32 + 6.0;
    let outer = r(right - total, y, total, 28.0);
    g.pill(outer, 13.0, 0x0EFFFFFF);
    g.outline(outer, 13.0, 1.0, 0x12FFFFFF);
    let mut x = outer.x + 3.0;
    for (i, o) in opts.iter().enumerate() {
        let w = widths[i];
        let b = r(x, y + 3.0, w, 22.0);
        let act = Act::CalidadSet(field, i as u8);
        let on = i as u8 == current;
        if on {
            let (fill, line) = if reduced {
                (0x2BFFD166u32, 0x66FFD166u32)
            } else if disabled {
                (0x28F5386A, 0x44FF7A9C)
            } else {
                (0x42F5386A, 0x57FF7A9C)
            };
            g.pill(b, 9.0, fill);
            g.outline(b, 9.0, 1.0, line);
        } else if hover == Some(act) && !disabled {
            g.pill(b, 9.0, 0x1CFFFFFF);
        }
        let col = if disabled {
            if on {
                0x99FFE7ED
            } else {
                0x80B8B3C2
            }
        } else if on {
            0xFFFFE7ED
        } else {
            0xFFB8B3C2
        };
        g.text(o, b, 11.5, on, Align::Center, col);
        hits.push((b, act));
        x += w + 2.0;
    }
}

fn label_row(g: &Gfx, x: f32, y: f32, w: f32, label: &str, sub: Option<&str>) {
    if let Some(sub) = sub {
        g.text(label, r(x, y + 1.0, w, 22.0), 13.0, false, Align::Left, INK);
        g.text(sub, r(x, y + 21.0, w, 13.0), 9.5, false, Align::Left, AMBER);
    } else {
        g.text(label, r(x, y, w, 38.0), 13.0, false, Align::Left, INK);
    }
}

fn qstat(g: &Gfx, x: f32, y: f32, w: f32, label: &str, value: &str, color: u32) {
    g.text(
        label,
        r(x, y, w - 120.0, 30.0),
        12.5,
        false,
        Align::Left,
        INK,
    );
    let tw = g.text_width(value, 11.5, true);
    g.text(
        value,
        r(x + w - tw - 14.0, y, tw + 2.0, 30.0),
        11.5,
        true,
        Align::Left,
        color,
    );
    status_dot(g, x + w - tw - 23.0, y + 15.0, color);
}

pub(crate) fn draw_calidad(
    g: &Gfx,
    w: f32,
    h: f32,
    hover: Option<Act>,
    view: &CalidadView,
) -> Vec<(R, Act)> {
    let mut hits: Vec<(R, Act)> = Vec::new();
    let whole = r(0.0, 0.0, w, h);
    g.pill(whole, 30.0, 0xDC1D1B22);
    g.outline(whole, 30.0, 1.0, LINE);
    let saved = view.settings.exp_values();
    let values = if view.compare { saved } else { view.effective };
    let reduced_flags: [bool; 8] = std::array::from_fn(|i| !view.compare && values[i] < saved[i]);

    // Cabecera
    let badge = r(32.0, 26.0, 44.0, 44.0);
    g.pill(badge, 15.0, 0x5CF5386A);
    g.outline(badge, 15.0, 1.0, 0x66FF7A9C);
    g.glyph('\u{E9D9}', badge, 21.0, 0xFFFFD0DB);
    g.text(
        "Calidad experimental",
        r(90.0, 22.0, 520.0, 26.0),
        21.0,
        true,
        Align::Left,
        INK,
    );
    let subtitle = if view.compare {
        "Perfil {} · comparando sin mejoras".replace(
            "{}",
            view.profile.map_or("Personalizado", |i| EXP_PROFILES[i]),
        )
    } else {
        format!(
            "Perfil {} · los cambios se aplican al instante",
            view.profile.map_or("Personalizado", |i| EXP_PROFILES[i])
        )
    };
    g.text(
        &subtitle,
        r(90.0, 49.0, 560.0, 18.0),
        13.0,
        false,
        Align::Left,
        SOFT,
    );
    let close = r(w - 32.0 - 34.0, 28.0, 34.0, 34.0);
    g.pill(
        close,
        17.0,
        if hover == Some(Act::CalidadClose) {
            0x33FFFFFF
        } else {
            0x1AFFFFFF
        },
    );
    g.outline(close, 17.0, 1.0, LINE);
    g.glyph('\u{E8BB}', close, 12.0, INK);
    hits.push((close, Act::CalidadClose));
    let exp_label = "EXPERIMENTAL";
    let ew = g.text_width(exp_label, 10.5, true) + 22.0;
    let er = r(close.x - 10.0 - ew, 32.0, ew, 26.0);
    g.pill(er, 13.0, 0x1AFFD166);
    g.outline(er, 13.0, 1.0, 0x48FFD166);
    g.text(exp_label, er, 10.5, true, Align::Center, AMBER);

    // Perfiles
    let mut px = 32.0;
    g.text(
        "PERFIL",
        r(px, 92.0, 50.0, 34.0),
        11.5,
        true,
        Align::Left,
        MUTED,
    );
    px += 54.0;
    for (i, name) in EXP_PROFILES.iter().enumerate() {
        let on = view.profile == Some(i);
        let cw = g.text_width(name, 12.5, on) + 26.0;
        let chip = r(px, 92.0, cw, 34.0);
        let act = Act::CalidadProfile(i);
        if on {
            g.pill(chip, 17.0, ACCENT);
            g.outline(chip, 17.0, 1.0, 0x33FFFFFF);
        } else {
            g.pill(
                chip,
                17.0,
                if hover == Some(act) {
                    0x22FFFFFF
                } else {
                    0x11FFFFFF
                },
            );
            g.outline(chip, 17.0, 1.0, 0x16FFFFFF);
        }
        g.text(
            name,
            chip,
            12.5,
            on,
            Align::Center,
            if on { 0xFFFFFFFF } else { 0xFFD7D3DF },
        );
        hits.push((chip, act));
        px += cw + 7.0;
    }
    let own = view.profile.is_none();
    let custom = "Personalizado";
    let cw = g.text_width(custom, 12.5, own) + 26.0;
    let chip = r(px, 92.0, cw, 34.0);
    if own {
        g.pill(chip, 17.0, ACCENT);
        g.outline(chip, 17.0, 1.0, 0x4DFFFFFF);
    } else {
        g.pill(chip, 17.0, 0x0DFFFFFF);
        g.outline(chip, 17.0, 1.0, 0x30FFFFFF);
    }
    g.text(
        custom,
        chip,
        12.5,
        own,
        Align::Center,
        if own { 0xFFFFFFFF } else { 0xFFB8B3C2 },
    );

    g.pill(r(32.0, 143.0, w - 64.0, 1.0), 0.5, 0x17FFFFFF);

    // Columna de imagen
    let (lx, lw) = (32.0, 470.0);
    g.text(
        "IMAGEN",
        r(lx, 158.0, 200.0, 22.0),
        11.0,
        true,
        Align::Left,
        MUTED,
    );
    let fields = [
        ExpField::Scale,
        ExpField::Detail,
        ExpField::Light,
        ExpField::Motion,
        ExpField::Hdr,
        ExpField::Deband,
        ExpField::Grain,
    ];
    for (i, field) in fields.into_iter().enumerate() {
        let idx = field.index();
        let y = 186.0 + i as f32 * 38.0;
        let reduced = reduced_flags[idx];
        label_row(
            g,
            lx,
            y,
            lw - 300.0,
            field.label(),
            reduced.then_some("reducido por rendimiento"),
        );
        segmented(
            g,
            lx + lw,
            y + 5.0,
            field,
            Seg {
                current: values[idx],
                reduced,
                disabled: false,
            },
            hover,
            &mut hits,
        );
    }
    // Nota del perfil
    let note_y = 462.0;
    let note_h = 68.0;
    g.pill(r(lx, note_y, lw, note_h), 15.0, 0x0CFFFFFF);
    g.outline(r(lx, note_y, lw, note_h), 15.0, 1.0, 0x12FFFFFF);
    g.text(
        &format!(
            "PERFIL {}",
            view.profile
                .map_or("PERSONALIZADO", |i| EXP_PROFILES[i])
                .to_uppercase()
        ),
        r(lx + 14.0, note_y + 10.0, lw - 28.0, 14.0),
        10.5,
        true,
        Align::Left,
        MUTED,
    );
    let summary = format!(
        "Movimiento {}, detalle {}, luz {} y audio {}.",
        field_label(ExpField::Motion, values[ExpField::Motion.index()]).to_lowercase(),
        field_label(ExpField::Detail, values[ExpField::Detail.index()]).to_lowercase(),
        field_label(ExpField::Light, values[ExpField::Light.index()]).to_lowercase(),
        field_label(ExpField::Audio, values[ExpField::Audio.index()]).to_lowercase(),
    );
    block(g, &summary, lx + 14.0, note_y + 29.0, lw - 28.0, SOFT);

    // Columna de audio y sistema
    let (rx, rw) = (538.0, 370.0);
    let audio = values[ExpField::Audio.index()];
    let audio_direct = view.settings.bitstream && audio != 0;
    let audio_state = if audio_direct {
        ("Sin efecto: audio directo", AMBER)
    } else if audio == 0 {
        ("Audio sin procesar", DIM)
    } else {
        ("Procesando audio", GREEN)
    };
    g.text(
        "AUDIO",
        r(rx, 158.0, 120.0, 22.0),
        11.0,
        true,
        Align::Left,
        MUTED,
    );
    let stw = g.text_width(audio_state.0, 11.0, true);
    g.text(
        audio_state.0,
        r(rx + rw - stw - 14.0, 158.0, stw + 2.0, 22.0),
        11.0,
        true,
        Align::Left,
        audio_state.1,
    );
    status_dot(g, rx + rw - stw - 23.0, 169.0, audio_state.1);
    label_row(g, rx, 186.0, rw - 250.0, "Procesamiento", None);
    segmented(
        g,
        rx + rw,
        191.0,
        ExpField::Audio,
        Seg {
            current: audio,
            reduced: audio_direct,
            disabled: audio_direct,
        },
        hover,
        &mut hits,
    );
    let limiter = if audio_direct {
        ("No aplica", AMBER)
    } else if audio == 0 {
        ("Apagado", DIM)
    } else {
        ("Activo", GREEN)
    };
    qstat(g, rx, 226.0, rw, "Limitador de picos", limiter.0, limiter.1);

    // Nota de audio
    let (nhead, ntext, note_amber) = if audio_direct {
        (
            "Audio directo activado",
            "El bitstream no se procesa. Desactívalo en Configuración → Audio para usar estos perfiles.",
            true,
        )
    } else {
        match audio {
            1 => (
                "IGUALAR VOLUMEN",
                "Nivela las subidas y bajadas del sonido; el limitador evita picos y saturación.",
                false,
            ),
            2 => (
                "VOCES",
                "Realza el habla con un filtro de presencia y compresión suave; el limitador protege.",
                false,
            ),
            3 => (
                "NOCHE",
                "Reduce los picos y suaviza las diferencias de volumen para escuchar de noche.",
                false,
            ),
            _ => (
                "AUDIO SIN PROCESAR",
                "El audio se reproduce sin aplicar ningún perfil.",
                false,
            ),
        }
    };
    let note_lines = lines(g, ntext, 12.0, rw - 28.0);
    let nh = 38.0 + note_lines.len() as f32 * 17.0;
    let nr = r(rx, 263.0, rw, nh);
    g.pill(nr, 15.0, if note_amber { 0x0EFFD166 } else { 0x0BFFFFFF });
    g.outline(
        nr,
        15.0,
        1.0,
        if note_amber { 0x33FFD166 } else { 0x12FFFFFF },
    );
    g.text(
        nhead,
        r(rx + 14.0, 263.0 + 10.0, rw - 28.0, 14.0),
        10.5,
        true,
        Align::Left,
        if note_amber { AMBER } else { MUTED },
    );
    block(
        g,
        ntext,
        rx + 14.0,
        263.0 + 29.0,
        rw - 28.0,
        if note_amber { 0xFFF0D9A4 } else { SOFT },
    );
    let mut sy = 263.0 + nh + 14.0;
    g.text(
        "SISTEMA",
        r(rx, sy, 120.0, 22.0),
        11.0,
        true,
        Align::Left,
        MUTED,
    );
    sy += 26.0;
    let hdr_setting = values[ExpField::Hdr.index()];
    let (hdr_label, hdr_color) = if view.hdr_on {
        ("Activo", GREEN)
    } else {
        ("Inactivo", AMBER)
    };
    qstat(g, rx, sy, rw, "Monitor HDR", hdr_label, hdr_color);
    sy += 30.0;
    if hdr_setting != 0 && !view.hdr_on {
        sy = small_block(
            g,
            "Activa HDR en Windows para que HDR automático tenga efecto.",
            rx,
            sy,
            rw,
        ) + 4.0;
    }
    let (perf_label, perf_color) = if view.perf_guard {
        ("Activa", GREEN)
    } else {
        ("Desactivada", DIM)
    };
    qstat(
        g,
        rx,
        sy,
        rw,
        "Protección de rendimiento",
        perf_label,
        perf_color,
    );
    sy += 30.0;
    if let Some(field) = view.perf_field {
        small_block(
            g,
            &format!(
                "Se redujo {} temporalmente; se restaura al recuperar la fluidez.",
                field.noun()
            ),
            rx,
            sy,
            rw,
        );
    } else if view.perf_guard {
        small_block(g, "Vigilando fotogramas perdidos.", rx, sy, rw);
    }

    // Al comparar, se atenúa el cuerpo como en el diseño.
    if view.compare {
        g.pill(r(24.0, 84.0, w - 48.0, 466.0), 22.0, 0x80121017);
    }

    // Pie
    let foot_y = h - 22.0 - 42.0;
    g.pill(r(32.0, foot_y - 14.0, w - 64.0, 1.0), 0.5, 0x17FFFFFF);
    let (clabel, cc) = if view.compare {
        ("Suelta para volver", 0xFFE7A8B8)
    } else {
        ("Mantén pulsado para comparar", INK)
    };
    let ctw = g.text_width(clabel, 12.5, true);
    let compare = r(32.0, foot_y, 18.0 * 2.0 + 15.0 + 9.0 + ctw, 42.0);
    let pressed = view.compare;
    g.pill(
        compare,
        21.0,
        if pressed {
            0x44F5386A
        } else if hover == Some(Act::CalidadCompare) {
            0x2EFFFFFF
        } else {
            0x1AFFFFFF
        },
    );
    g.outline(compare, 21.0, 1.0, if pressed { 0x9CFF7A9C } else { LINE });
    g.glyph(
        '\u{E7B3}',
        r(compare.x + 16.0, compare.y, 16.0, 42.0),
        15.0,
        if pressed { ROSE } else { 0xFFC3BFCB },
    );
    g.text(
        clabel,
        r(compare.x + 40.0, compare.y, ctw + 2.0, 42.0),
        12.5,
        true,
        Align::Left,
        cc,
    );
    hits.push((compare, Act::CalidadCompare));
    let done_label = "Listo";
    let dw = g.text_width(done_label, 13.5, true) + 50.0;
    let done = r(w - 32.0 - dw, foot_y, dw, 42.0);
    g.pill(
        done,
        21.0,
        if hover == Some(Act::CalidadClose) {
            0xFFFF5C86
        } else {
            ACCENT
        },
    );
    g.outline(done, 21.0, 1.0, 0x33FFFFFF);
    g.text(done_label, done, 13.5, true, Align::Center, 0xFFFFFFFF);
    hits.push((done, Act::CalidadClose));
    let save = "Se guarda automáticamente";
    let save_w = g.text_width(save, 11.5, false);
    g.text(
        save,
        r(done.x - 14.0 - save_w, foot_y, save_w + 2.0, 42.0),
        11.5,
        false,
        Align::Left,
        DIM,
    );

    hits
}

fn field_label(field: ExpField, value: u8) -> &'static str {
    field
        .options()
        .get(value as usize)
        .copied()
        .unwrap_or("Apagado")
}
