//! Barra de controles, OSD, avisos y dibujo de menús flotantes.
use super::*;

/// Zonas del panel inferior para un ancho y alto dados.
pub(crate) struct Areas {
    pub(crate) panel: R,
    pub(crate) seek: R,
    pub(crate) boosts: R,
    pub(crate) sound: R,
    pub(crate) info: R,
    pub(crate) osd: R,
    pub(crate) small: bool,
}

impl App {
    pub(crate) fn areas(&self, w: f32, h: f32) -> Areas {
        let info = self.info.as_ref().map_or(0.0, |l| {
            l.iter()
                .map(|t| self.gfx.text_width(t, 13.0, false))
                .fold(120.0, f32::max)
                + 36.0
        });
        let osd = match &self.osd {
            Some(Notice::Text(t)) => (self.gfx.text_width(t, 16.0, false) + 40.0).max(132.0),
            _ => 132.0,
        };
        let time = self.gfx.text_width("0:00:00", 12.5, false) + 14.0;
        let (pw, y, small) = (w - 2.0 * EDGE, h - BELOW, w < 940.0);
        let bx = if small {
            EDGE
        } else {
            w / 2.0 - 34.0 - 120.0 + 20.0 - 145.0
        };
        let osd_y = if self.player.loaded {
            EDGE
        } else {
            (y - 80.0).max(6.0)
        };
        Areas {
            panel: r(EDGE, y, pw, PANEL),
            seek: r(EDGE + 22.0 + time, y + 11.0, pw - 44.0 - 2.0 * time, 30.0),
            boosts: r(bx, (y - 12.0 - 248.0).max(6.0), 290.0, 248.0),
            sound: r(w - EDGE - 220.0, y - 60.0, 220.0, 48.0),
            info: r(w - EDGE - info, EDGE, info, 168.0),
            osd: r(EDGE, osd_y, osd, 64.0),
            small,
        }
    }

    pub(crate) fn busy(&self) -> bool {
        !self.player.loaded
            || self.over.pressed.is_some_and(Act::slider)
            || self.open != Open::None
            || !self.popups.is_empty()
    }

    pub(crate) fn timer(&mut self, t: usize) {
        match t {
            T_HIDE => {
                let over_panel = self.over.hover.is_some() || self.on_list();
                if !over_panel && !self.busy() {
                    self.hide_panel()
                }
            }
            T_OSD => {
                self.stop(t);
                self.osd = None;
                self.over.dirty = true
            }
            T_INFO => {
                if self.info.is_some() {
                    self.info = Some(self.player.details());
                    self.over.dirty = true
                }
            }
            T_TIP => {
                self.stop(t);
                self.tip_on = self.tip.is_some();
                self.over.dirty = true
            }
            T_PERF => self.perf_tick(),
            T_SCALE => {
                self.stop(t);
                self.player.refresh_scaling();
            }
            T_COMPARE => self.compare_tick(),
            _ => {}
        }
    }

    /// Vigila los fotogramas perdidos y reduce temporalmente la mejora más costosa.
    fn perf_tick(&mut self) {
        if !self.perf_timer {
            return;
        }
        let active = self.player.settings.experimental
            && self.player.settings.exp_perf_guard
            && self.player.loaded;
        if !active {
            self.perf_timer = false;
            self.stop(T_PERF);
            return;
        }
        self.after(T_PERF, 2000);
        if self.player.paused || self.player.ended || self.player.exp_compare {
            self.perf_last = None;
            self.perf_good = 0;
            return;
        }
        let drops = match &self.player.mpv {
            Some(m) => m.number("frame-drop-count") + m.number("decoder-frame-drop-count"),
            None => return,
        };
        let Some(prev) = self.perf_last.replace(drops) else {
            return;
        };
        let delta = drops - prev;
        let mut changed = false;
        if delta >= 4.0 {
            if let Some(field) = self.player.next_perf_reduction() {
                self.player.exp_perf_level += 1;
                self.perf_good = 0;
                self.player.apply();
                self.player.notice = Some(Notice::Text(format!(
                    "Protección de rendimiento: {} reducido temporalmente",
                    field.noun()
                )));
                if let Some(q) = &mut self.calidad {
                    q.w.dirty = true;
                }
                changed = true;
            }
        } else if delta <= 0.0 {
            if self.player.exp_perf_level > 0 {
                self.perf_good += 1;
                if self.perf_good >= 8 {
                    self.player.exp_perf_level = 0;
                    self.perf_good = 0;
                    self.player.apply();
                    self.player.notice =
                        Some(Notice::Text("Mejoras de calidad restauradas".into()));
                    if let Some(q) = &mut self.calidad {
                        q.w.dirty = true;
                    }
                    changed = true;
                }
            }
        } else {
            self.perf_good = 0;
        }
        if changed {
            self.over.dirty = true;
            self.sync();
        }
    }

    pub(crate) fn on_list(&self) -> bool {
        self.panel && self.list.as_ref().is_some_and(|l| under(l.w.h))
    }

    pub fn show_panel(&mut self) {
        if !self.panel {
            self.panel = true;
            self.over.dirty = true
        }
        if CURSOR.get().is_none() {
            CURSOR.set(Some(IDC_ARROW))
        }
        self.after(T_HIDE, 2500);
    }

    pub(crate) fn hide_panel(&mut self) {
        if !self.player.loaded {
            return;
        }
        self.stop(T_HIDE);
        self.panel = false;
        self.tip = None;
        self.tip_on = false;
        self.over.dirty = true;
        if FULL.get() && under(self.over.h) {
            CURSOR.set(None);
            unsafe {
                SetCursor(None);
            }
        }
    }

    pub(crate) fn draw_over(
        &self,
        g: &Gfx,
        w: f32,
        h: f32,
        hover: Option<Act>,
        mouse: (f32, f32),
    ) -> Vec<(R, Act)> {
        let (p, a) = (&self.player, self.areas(w, h));
        let mut hits = vec![];
        if let Some(hit) = self.draw_split_overlay(g, w, h, hover) {
            hits.push(hit);
        }
        if p.settings.experimental && !p.exp_compare {
            self.draw_perf_toast(g, w);
        }
        if let Some(n) = &self.osd {
            piece(g, a.osd, 22.0);
            if let Notice::Text(t) = n {
                g.text(t, a.osd, 16.0, false, Align::Center, INK)
            } else {
                let (x, y) = a.osd.mid();
                g.circle(x, y, 23.0, Paint::Fill, ACCENT);
                g.glyph(
                    match n {
                        Notice::Play => '\u{E768}',
                        Notice::Pause => '\u{E769}',
                        _ => '\u{E722}',
                    },
                    r(x - 23.0, y - 23.0, 46.0, 46.0),
                    20.0,
                    INK,
                );
            }
        }
        if let Some(l) = &self.info {
            piece(g, a.info, 22.0);
            g.text(
                "Información",
                r(a.info.x + 20.0, a.info.y + 13.0, 200.0, 22.0),
                14.0,
                true,
                Align::Left,
                INK,
            );
            for (i, t) in l.iter().enumerate() {
                g.text(
                    t,
                    r(
                        a.info.x + 20.0,
                        a.info.y + 42.0 + 22.0 * i as f32,
                        a.info.w - 22.0,
                        22.0,
                    ),
                    13.0,
                    false,
                    Align::Left,
                    INK,
                )
            }
        }
        if !self.panel {
            return hits;
        }

        piece(g, a.panel, 30.0);
        hits.push((a.panel, Act::Nothing));
        let (left, right) = (a.panel.x + 22.0, a.panel.x + a.panel.w - 22.0);
        g.text(
            &clock(p.time),
            r(left, a.seek.y, 90.0, a.seek.h),
            12.5,
            false,
            Align::Left,
            INK,
        );
        g.text(
            &clock(p.duration),
            r(right - 90.0, a.seek.y, 90.0, a.seek.h),
            12.5,
            false,
            Align::Right,
            SOFT,
        );
        track(
            g,
            a.seek,
            p.time / p.duration.max(0.001),
            ACCENT,
            if !p.loaded {
                0.0
            } else if hover == Some(Act::Seek) {
                9.0
            } else {
                8.0
            },
        );
        if p.loaded {
            hits.push((a.seek, Act::Seek))
        }

        let y = a.panel.y + 45.0;
        // En una ventana pequeña quedan los botones básicos; los demás están en el menú y en los atajos.
        let (small, gap) = (a.small, if a.panel.w > 1044.0 { 6.0 } else { 0.0 });
        let mut button = |x: f32, bw: f32, act: Act, ch: char, size: f32, on: bool, c: u32| {
            let b = r(x, y + 6.0, bw, 40.0);
            let disc = r(
                x + (bw - bw.min(40.0)) / 2.0,
                b.y + if bw < 40.0 { (40.0 - bw) / 2.0 } else { 0.0 },
                bw.min(40.0),
                bw.min(40.0),
            );
            if hover == Some(act) {
                g.pill(
                    disc,
                    20.0,
                    if act == Act::Close {
                        ACCENT
                    } else {
                        0x33FFFFFF
                    },
                )
            } else if on {
                g.pill(disc, 20.0, 0x2BFFFFFF)
            }
            if ch == ' ' {
                g.icon(
                    "M2 2.5V14.5M6 2.8L15 8.5L6 14.2Z",
                    r(b.x + 11.5, b.y + 11.5, 17.0, 17.0),
                    17.0,
                    Paint::Stroke(1.4),
                    c,
                )
            } else {
                g.glyph(ch, b, size, c)
            }
            hits.push((b, act));
            x + bw + gap
        };
        let mid = a.panel.x + a.panel.w / 2.0;
        let play = if p.loaded && !p.paused {
            '\u{E769}'
        } else {
            '\u{E768}'
        };
        let lit = |on: bool| if on { ROSE } else { INK };
        let start = mid
            - 34.0
            - if small {
                40.0
            } else {
                3.0 * (40.0 + gap) + gap
            };
        if !small {
            let x = button(
                start,
                40.0,
                Act::Boosts,
                '\u{E9E9}',
                17.0,
                (self.open == Open::Boosts) || (self.calidad.is_some() && p.settings.experimental),
                INK,
            );
            button(x, 40.0, Act::Stop, '\u{E71A}', 17.0, false, INK);
        }
        button(
            mid - 74.0 - gap,
            40.0,
            Act::Prev,
            '\u{E892}',
            17.0,
            false,
            INK,
        );
        let x = button(
            mid + 34.0 + gap,
            40.0,
            Act::Next,
            '\u{E893}',
            17.0,
            false,
            INK,
        );
        if !small {
            let x = button(x, 40.0, Act::Frame, ' ', 17.0, false, INK);
            button(
                x,
                40.0,
                Act::List,
                '\u{E8FD}',
                17.0,
                self.list.is_some(),
                INK,
            );
        }

        // Botones de la ventana, volumen y repetir, de derecha a izquierda.
        let bw = if small { 30.0 } else { 34.0 };
        // Sin vídeo no hay ventana que minimizar o maximizar: en la barra solo queda cerrar.
        let big = FULL.get() || unsafe { IsZoomed(self.main.h).as_bool() };
        let controls: Vec<(char, Act)> = if p.loaded {
            vec![
                ('\u{E921}', Act::Min),
                (if big { '\u{E923}' } else { '\u{E922}' }, Act::Max),
                ('\u{E8BB}', Act::Close),
            ]
        } else {
            vec![('\u{E8BB}', Act::Close)]
        };
        let mut x = right + 8.0 - controls.len() as f32 * bw;
        for (i, (ch, act)) in controls.into_iter().enumerate() {
            button(x + bw * i as f32, bw, act, ch, 10.0, false, INK);
        }
        x -= 7.0;
        g.rect(r(x, y + 15.0, 1.0, 22.0), 0x33FFFFFF);
        x -= 6.0;
        let (quiet, sound) = (
            if p.muted { '\u{E74F}' } else { '\u{E767}' },
            if small { Act::Sound } else { Act::Mute },
        );
        if small {
            button(
                x - 40.0,
                40.0,
                sound,
                quiet,
                17.0,
                self.open == Open::Sound,
                lit(p.muted),
            );
            button(
                x - 80.0,
                40.0,
                Act::List,
                '\u{E8FD}',
                17.0,
                self.list.is_some(),
                INK,
            );
        } else {
            let v = r(x - 78.0, y + 6.0, 72.0, 40.0);
            button(v.x - 42.0, 40.0, sound, quiet, 17.0, false, lit(p.muted));
            button(
                v.x - 82.0 - gap,
                40.0,
                Act::Loop,
                '\u{E72C}',
                17.0,
                p.looping,
                lit(p.looping),
            );
            track(
                g,
                v,
                if p.muted { 0.0 } else { p.volume / 100.0 },
                INK,
                if hover == Some(Act::Volume) { 7.0 } else { 0.0 },
            );
            hits.push((v, Act::Volume));
        }

        // Título y, a su lado, lo que depende del video abierto.
        let extra = if p.loaded && !small {
            126.0 + 2.0 * gap
        } else {
            0.0
        };
        let name = p.name();
        let name = name.as_deref().unwrap_or("VibePlayer");
        let edge = if small { mid - 82.0 } else { start - 6.0 };
        let is_url = p.current().is_some_and(player::is_url);
        let icon = if is_url { 24.0 } else { 0.0 };
        if is_url {
            g.glyph('\u{E774}', r(left, y + 6.0, 20.0, 40.0), 15.0, ROSE)
        }
        let nw = g
            .text_width(name, 14.0, true)
            .min(edge - left - extra - icon)
            .min(260.0);
        let t = r(left + icon, y + 6.0, nw, 40.0);
        g.text(name, t, 14.0, true, Align::Left, INK);
        hits.push((r(left, y + 6.0, icon + nw, 40.0), Act::Name));
        if extra > 0.0 {
            let mut x = left + icon + nw + 6.0;
            for (act, ch, on, c) in [
                (Act::Info, '\u{E946}', self.info.is_some(), INK),
                (Act::Shot, '\u{E722}', false, INK),
                (Act::Subs, '\u{E7F0}', false, lit(p.subs)),
            ] {
                let b = r(x, y + 6.0, 40.0, 40.0);
                if hover == Some(act) {
                    g.pill(b, 20.0, 0x33FFFFFF)
                } else if on {
                    g.pill(b, 20.0, 0x2BFFFFFF)
                }
                g.glyph(ch, b, 17.0, c);
                hits.push((b, act));
                x += 40.0 + gap;
            }
        }
        let (cx, cy) = (mid, y + 26.0);
        if hover == Some(Act::Play) {
            g.circle(cx, cy, 29.0, Paint::Fill, 0x40F5386A)
        }
        g.circle(cx, cy, 26.0, Paint::Fill, ACCENT);
        g.glyph(play, r(cx - 26.0, y, 52.0, 52.0), 22.0, 0xFFFFFFFF);
        hits.push((r(cx - 26.0, y, 52.0, 52.0), Act::Play));

        let news = match &self.update {
            Status::Ready(v, _) => format!("Actualizar a {v}"),
            Status::Available(v) => format!("Descargar {v}"),
            _ => String::new(),
        };
        if !news.is_empty() && self.open != Open::Boosts {
            let b = r(
                a.panel.x,
                a.panel.y - 42.0,
                g.text_width(&news, 12.5, true) + 32.0,
                30.0,
            );
            g.pill(
                b,
                15.0,
                if hover == Some(Act::Update) {
                    0xFFFF5C86
                } else {
                    ACCENT
                },
            );
            g.text(&news, b, 12.5, true, Align::Center, 0xFFFFFFFF);
            hits.push((b, Act::Update));
        }
        if self.open == Open::Boosts && !p.settings.experimental {
            let b = a.boosts;
            piece(g, b, 22.0);
            hits.push((b, Act::Nothing));
            g.text(
                "Mejoras de imagen y sonido",
                r(b.x + 20.0, b.y + 14.0, b.w - 30.0, 22.0),
                14.0,
                true,
                Align::Left,
                INK,
            );
            let mut s = p.settings.clone();
            for (i, (t, get)) in BOOSTS.iter().enumerate() {
                let row = r(b.x + 20.0, b.y + 44.0 + 38.0 * i as f32, b.w - 40.0, 38.0);
                check(g, row, t, *get(&mut s), hover == Some(Act::Boost(i)), false);
                hits.push((row, Act::Boost(i)));
            }
        }
        if self.open == Open::Sound {
            let b = a.sound;
            piece(g, b, 22.0);
            hits.push((b, Act::Nothing));
            let m = r(b.x + 6.0, b.y + 4.0, 40.0, 40.0);
            if hover == Some(Act::Mute) {
                g.pill(m, 20.0, 0x33FFFFFF)
            }
            g.glyph(quiet, m, 17.0, lit(p.muted));
            let v = if p.muted { 0.0 } else { p.volume };
            let s = r(b.x + 54.0, b.y, 122.0, 48.0);
            track(g, s, v / 100.0, INK, 7.0);
            g.text(
                &format!("{v:.0}"),
                r(b.x + 180.0, b.y, 36.0, 48.0),
                13.0,
                false,
                Align::Center,
                INK,
            );
            hits.push((m, Act::Mute));
            hits.push((s, Act::Volume));
        }
        // Avisos: el momento del video bajo el cursor o el nombre del botón.
        let seek = p.loaded && hover == Some(Act::Seek);
        let label = if seek {
            clock(((mouse.0 - a.seek.x) / a.seek.w).clamp(0.0, 1.0) as f64 * p.duration)
        } else {
            self.tip
                .filter(|_| self.tip_on)
                .map_or("", |t| {
                    if t.0 == Act::Name {
                        name
                    } else if t.0 == Act::Boosts && p.settings.experimental {
                        "Calidad experimental"
                    } else {
                        tip(t.0)
                    }
                })
                .into()
        };
        if !label.is_empty() {
            let tw = (g.text_width(&label, 12.0, false) + 24.0).min(w - 40.0);
            let mid = if seek {
                mouse.0
            } else {
                self.tip.map_or(0.0, |t| t.1.x + t.1.w / 2.0)
            };
            let b = r(
                (mid - tw / 2.0).clamp(20.0, (w - tw - 20.0).max(20.0)),
                a.panel.y - 36.0,
                tw,
                28.0,
            );
            g.pill(b, 14.0, 0xF0211D28);
            g.outline(b, 14.0, 1.0, LINE);
            g.text(
                &label,
                r(b.x + 11.0, b.y, b.w - 22.0, b.h),
                12.0,
                false,
                Align::Center,
                INK,
            );
        }
        hits
    }

    /// Aviso superior de protección de rendimiento, visible también con los controles ocultos.
    fn draw_perf_toast(&self, g: &Gfx, w: f32) {
        let Some(field) = self.player.perf_reduction_field() else {
            return;
        };
        let text = format!(
            "Protección de rendimiento: {} reducido temporalmente",
            field.noun()
        );
        let (icon, tint, bg, border) = ('\u{E7BA}', 0xFFFFD166, 0x33FFD166, 0x66FFD166);
        let tw = (g.text_width(&text, 12.5, true) + 66.0).min(w - 40.0);
        let b = r(((w - tw) / 2.0).max(20.0), 18.0, tw, 40.0);
        g.pill(b, 20.0, 0xF21D1B24);
        g.outline(b, 20.0, 1.0, border);
        g.circle(b.x + 20.0, b.y + 20.0, 12.0, Paint::Fill, bg);
        g.glyph(icon, r(b.x + 12.0, b.y, 16.0, 40.0), 13.0, tint);
        g.text(
            &text,
            r(b.x + 38.0, b.y, tw - 46.0, 40.0),
            12.5,
            true,
            Align::Left,
            INK,
        );
    }

    /// Vista de comparación dividida: original a la izquierda y mejoras a la derecha.
    /// Devuelve el interruptor superior, que vuelve a pulsarse para desactivar la comparación.
    fn draw_split_overlay(&self, g: &Gfx, w: f32, _h: f32, hover: Option<Act>) -> Option<(R, Act)> {
        let p = &self.player;
        if !p.exp_compare || !p.settings.experimental {
            return None;
        }
        let ready = self.compare.as_ref().filter(|c| c.ready);
        let hot = hover == Some(Act::CalidadCompare);
        let (hint, sub, tint, border) = if ready.is_some() {
            (
                "Mitad y mitad",
                "Pulsa para quitar",
                ROSE,
                if hot { 0xCCFF9AB4 } else { 0x66FF7A9C },
            )
        } else {
            (
                "Preparando comparación…",
                "Pulsa para cancelar",
                0xFFD3CF,
                if hot { 0x99FFFFFF } else { LINE },
            )
        };
        let block = g
            .text_width(hint, 12.5, true)
            .max(g.text_width(sub, 10.5, false));
        let tw = (92.0 + block).min(w - 40.0);
        let b = r(((w - tw) / 2.0).max(20.0), 18.0, tw, 44.0);
        if let Some(c) = ready {
            let v = c.plan.video;
            g.pill(r(c.plan.divider - 2.0, v.y, 4.0, v.h), 2.0, 0x52000000);
            g.pill(r(c.plan.divider - 1.0, v.y, 2.0, v.h), 1.0, 0xF2FFFFFF);
            if v.w >= 540.0 {
                let y = v.y + 16.0;
                let lp = "ORIGINAL";
                let lw = g.text_width(lp, 10.5, true) + 24.0;
                let lb = r(v.x + 16.0, y, lw, 26.0);
                g.pill(lb, 13.0, 0xD91D1B24);
                g.outline(lb, 13.0, 1.0, 0x33FFFFFF);
                g.text(lp, lb, 10.5, true, Align::Center, INK);
                let rp = "CON MEJORAS";
                let rw = g.text_width(rp, 10.5, true) + 34.0;
                let rb = r(v.x + v.w - 16.0 - rw, y, rw, 26.0);
                g.pill(rb, 13.0, 0xE61D1B24);
                g.outline(rb, 13.0, 1.0, 0x66FF7A9C);
                g.circle(rb.x + 13.0, rb.y + 13.0, 3.0, Paint::Fill, ROSE);
                g.text(
                    rp,
                    r(rb.x + 21.0, rb.y, rw - 24.0, 26.0),
                    10.5,
                    true,
                    Align::Left,
                    0xFFFFE7ED,
                );
            }
        }
        // El interruptor se dibuja encima de la línea divisoria para que esta no lo cruce.
        g.pill(b, 22.0, if hot { 0xF23A1E2B } else { 0xF01D1B24 });
        g.outline(b, 22.0, if hot { 1.5 } else { 1.0 }, border);
        g.circle(b.x + 20.0, b.y + 22.0, 12.0, Paint::Fill, 0x33F5386A);
        g.glyph('\u{E7B3}', r(b.x + 12.0, b.y + 2.0, 16.0, 40.0), 13.0, tint);
        g.text(
            hint,
            r(b.x + 38.0, b.y + 5.0, block + 2.0, 20.0),
            12.5,
            true,
            Align::Left,
            INK,
        );
        g.text(
            sub,
            r(b.x + 38.0, b.y + 22.0, block + 2.0, 17.0),
            10.5,
            false,
            Align::Left,
            if hot { 0xFFFFD6E0 } else { SOFT },
        );
        let sx = b.x + tw - 14.0 - 30.0;
        g.pill(r(sx, b.y + 13.0, 30.0, 18.0), 9.0, ACCENT);
        g.circle(sx + 21.0, b.y + 22.0, 6.5, Paint::Fill, 0xFFFFFFFF);
        Some((b, Act::CalidadCompare))
    }

    pub(crate) fn draw_list(
        &self,
        g: &Gfx,
        w: f32,
        h: f32,
        hover: Option<Act>,
        scroll: f32,
        sel: Option<usize>,
    ) -> Vec<(R, Act)> {
        let mut hits = vec![];
        piece(g, r(0.0, 0.0, w, h), 24.0);
        let view = r(0.0, LIST_HEAD, w, h - LIST_HEAD - 10.0);
        g.clip(view, || {
            for (i, f) in self.player.items.iter().enumerate() {
                let row = r(
                    10.0,
                    view.y + LIST_ROW * i as f32 - scroll,
                    w - 20.0,
                    LIST_ROW,
                );
                if row.y + row.h <= view.y || row.y >= view.y + view.h {
                    continue;
                }
                let now = self.player.index == Some(i);
                let fill = if now {
                    0x80F5386A
                } else if sel == Some(i) {
                    0x26FFFFFF
                } else if hover == Some(Act::ListRow(i)) {
                    0x1AFFFFFF
                } else {
                    0
                };
                if fill != 0 {
                    g.pill(r(row.x, row.y + 1.0, row.w, row.h - 2.0), 14.0, fill)
                }
                let length = self
                    .lengths
                    .get(f)
                    .copied()
                    .flatten()
                    .or(Some(self.player.duration).filter(|d| now && *d > 0.0))
                    .map_or(String::new(), clock);
                let lw = if length.is_empty() {
                    0.0
                } else {
                    g.text_width(&length, 12.0, false) + 12.0
                };
                g.text(
                    &player::display(f),
                    r(row.x + 14.0, row.y, row.w - 28.0 - lw, row.h),
                    13.0,
                    now,
                    Align::Left,
                    INK,
                );
                g.text(
                    &length,
                    r(row.x, row.y, row.w - 14.0, row.h),
                    12.0,
                    false,
                    Align::Right,
                    if now { INK } else { SOFT },
                );
                let top = row.y.max(view.y);
                hits.push((
                    r(
                        row.x,
                        top,
                        row.w,
                        (row.y + row.h).min(view.y + view.h) - top,
                    ),
                    Act::ListRow(i),
                ));
            }
        });
        g.text(
            "Lista de reproducción",
            r(24.0, 8.0, w - 120.0, 40.0),
            14.0,
            true,
            Align::Left,
            INK,
        );
        for (i, (ch, a)) in [('\u{E710}', Act::ListAdd), ('\u{E8BB}', Act::ListClose)]
            .into_iter()
            .enumerate()
        {
            let b = r(w - 80.0 + 34.0 * i as f32, 11.0, 34.0, 34.0);
            if hover == Some(a) {
                g.pill(b, 17.0, 0x33FFFFFF)
            }
            g.glyph(ch, b, if i == 0 { 14.0 } else { 11.0 }, INK);
            hits.push((b, a));
        }
        hits
    }
}

pub(crate) fn under(h: HWND) -> bool {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
        WindowFromPoint(p) == h
    }
}

/// Texto del aviso de cada botón. El del título es el nombre completo del video.
pub(crate) fn tip(a: Act) -> &'static str {
    match a {
        Act::Info => "Información (I)",
        Act::Shot => "Capturar fotograma (C)",
        Act::Subs => "Mostrar subtítulos (V)",
        Act::Boosts => "Mejoras de imagen y sonido",
        Act::Stop => "Detener (S)",
        Act::Prev => "Anterior (Re Pág)",
        Act::Play => "Reproducir/Pausa (Espacio)",
        Act::Next => "Siguiente (Av Pág)",
        Act::Frame => "Avanzar un fotograma (.)",
        Act::List => "Lista de reproducción (L)",
        Act::Loop => "Repetir",
        Act::Sound => "Volumen (flechas arriba y abajo)",
        Act::Mute => "Silenciar (M)",
        Act::Min => "Minimizar",
        Act::Max => "Maximizar o restaurar",
        Act::Close => "Cerrar",
        Act::Name => "-",
        _ => "",
    }
}

/// Pieza flotante: tinte y borde fino sobre el vidrio.
fn piece(g: &Gfx, a: R, radius: f32) {
    g.pill(a, radius, GLASS);
    g.outline(a, radius, 1.0, LINE)
}

pub(crate) fn track(g: &Gfx, a: R, t: f64, fill: u32, knob: f32) {
    let (y, x) = (a.y + a.h / 2.0, t.clamp(0.0, 1.0) as f32 * a.w);
    g.pill(r(a.x, y - 3.0, a.w, 6.0), 3.0, 0x33FFFFFF);
    if x > 0.5 {
        g.pill(r(a.x, y - 3.0, x.max(6.0), 6.0), 3.0, fill)
    }
    if knob > 0.0 {
        g.circle(a.x + x, y, knob, Paint::Fill, 0xFFFFFFFF)
    }
}

/// Interruptor con su texto a la izquierda.
pub(crate) fn check(g: &Gfx, a: R, label: &str, on: bool, hover: bool, focus: bool) {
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
        g.outline(r(b.x - 3.0, b.y - 3.0, 46.0, 29.0), 14.5, 1.5, INK)
    }
    g.text(
        label,
        r(a.x, a.y, a.w - 48.0, a.h),
        13.0,
        false,
        Align::Left,
        INK,
    );
}

pub(crate) fn popup_rows(p: &Popup, w: f32) -> Vec<R> {
    let mut y = POP - p.scroll;
    p.items
        .iter()
        .map(|i| {
            let h = Popup::height(i);
            let a = r(POP, y, w - 2.0 * POP, h);
            y += h;
            a
        })
        .collect()
}

pub(crate) fn draw_popup(g: &Gfx, w: f32, h: f32, p: &Popup, rows: Vec<R>) -> Vec<(R, Act)> {
    piece(g, r(0.0, 0.0, w, h), 18.0);
    g.clip(r(0.0, 5.0, w, h - 10.0), || {
        for (i, (it, a)) in p.items.iter().zip(rows).enumerate() {
            if a.y + a.h < 0.0 || a.y > h {
                continue;
            }
            if it.line {
                g.rect(r(a.x + 11.0, a.y + a.h / 2.0, a.w - 22.0, 1.0), LINE);
                continue;
            }
            let on = p.sel == Some(i);
            if on {
                g.pill(a, 11.0, ACCENT)
            }
            let (ink, soft) = if on {
                (0xFFFFFFFF, 0xFFFFFFFF)
            } else if it.on {
                (INK, SOFT)
            } else {
                (0xFF837E8D, 0xFF6E6978)
            };
            let end = r(a.x, a.y, a.w - 11.0, a.h);
            let key = if it.key.is_empty() {
                0.0
            } else {
                g.text_width(it.key, 11.5, false) + 8.0
            };
            g.text(
                &it.label,
                r(
                    a.x + 11.0,
                    a.y,
                    a.w - 22.0
                        - key
                        - if it.checked || !it.sub.is_empty() {
                            18.0
                        } else {
                            0.0
                        },
                    a.h,
                ),
                12.5,
                false,
                Align::Left,
                ink,
            );
            g.text(it.key, end, 11.5, false, Align::Right, soft);
            let mark = r(end.x + end.w - key - 14.0, a.y, 14.0, a.h);
            if !it.sub.is_empty() {
                g.glyph('\u{E76C}', mark, 9.0, soft)
            } else if it.checked {
                g.glyph('\u{E73E}', mark, 12.0, if on { INK } else { ROSE })
            }
        }
    });
    vec![]
}
