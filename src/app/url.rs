//! Diálogo «Abrir URL»: campo de texto, validación, recientes y apertura de enlaces directos.
use super::*;

const RECENT_SHOWN: usize = 2;
const RECENT_SAVED: usize = 8;
const URL_W: f32 = 632.0;
const PAD: f32 = 32.0;
const HEAD: f32 = 46.0;
const FIELD_H: f32 = 58.0;
const ROW_H: f32 = 42.0;
const ROW_GAP: f32 = 7.0;
const TEXT_SIZE: f32 = 14.5;

pub struct UrlDialog {
    pub w: Win,
    pub text: String,
    /// Posición del cursor, en caracteres.
    pub caret: usize,
    /// Ancla de la selección, si la hay, en caracteres.
    pub sel: Option<usize>,
    pub error: Option<String>,
}

#[derive(Clone)]
pub(crate) struct UrlView {
    pub text: String,
    pub caret: usize,
    pub sel: Option<usize>,
    pub error: Option<String>,
}

struct Geom {
    field: R,
    text_x: f32,
    text_w: f32,
    paste: R,
    close: R,
    cancel: R,
    play: R,
    rows: Vec<R>,
    meta_y: f32,
}

fn geom(w: f32, recent_count: usize) -> Geom {
    let n = recent_count.min(RECENT_SHOWN);
    let content_w = w - 2.0 * PAD;
    let field = r(PAD, 30.0 + HEAD + 23.0, content_w, FIELD_H);
    let paste = r(field.x + field.w - 86.0, field.y + 11.0, 76.0, 36.0);
    let text_x = field.x + 43.0;
    let text_w = (paste.x - 10.0 - text_x).max(40.0);
    let meta_y = field.y + field.h + 10.0;
    let mut y = meta_y + 18.0;
    let mut rows = Vec::new();
    if n > 0 {
        y += 20.0 + 16.0 + 8.0;
        for _ in 0..n {
            rows.push(r(PAD, y, content_w, ROW_H));
            y += ROW_H + ROW_GAP;
        }
        y -= ROW_GAP;
    }
    let footer_y = y + 22.0;
    let play = r(w - PAD - 150.0, footer_y, 150.0, 42.0);
    let cancel = r(play.x - 10.0 - 98.0, footer_y, 98.0, 42.0);
    let close = r(w - PAD - 34.0, 27.0, 34.0, 34.0);
    Geom {
        field,
        text_x,
        text_w,
        paste,
        close,
        cancel,
        play,
        rows,
        meta_y,
    }
}

fn dialog_height(recent_count: usize) -> f32 {
    let n = recent_count.min(RECENT_SHOWN);
    let mut h = 30.0 + HEAD + 23.0 + FIELD_H + 10.0 + 18.0;
    if n > 0 {
        h += 20.0 + 16.0 + 8.0 + n as f32 * ROW_H + (n - 1) as f32 * ROW_GAP;
    }
    h + 22.0 + 42.0 + 26.0
}

/// Valida un enlace directo. Acepta `host/ruta` sin esquema y le añade `https://`.
/// Rechaza espacios, esquemas desconocidos y páginas web que mpv no puede reproducir sin yt-dlp.
fn clean_url(raw: &str) -> std::result::Result<String, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("Escribe una dirección.".into());
    }
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("La dirección no puede tener espacios.".into());
    }
    if s.chars().count() > 2048 {
        return Err("La dirección es demasiado larga.".into());
    }
    let url = if s.contains("://") {
        s.to_string()
    } else if s.contains('.') {
        format!("https://{s}")
    } else {
        return Err("Usa un enlace directo (https://, rtsp://…).".into());
    };
    let (scheme, rest) = url.split_once("://").unwrap();
    let scheme = scheme.to_ascii_lowercase();
    const ALLOWED: [&str; 12] = [
        "http", "https", "rtsp", "rtsps", "rtmp", "rtmps", "ftp", "ftps", "mms", "mmsh", "udp",
        "tcp",
    ];
    if !ALLOWED.contains(&scheme.as_str()) {
        return Err("Usa un enlace directo (https://, rtsp://…).".into());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        return Err("Falta el servidor en la dirección.".into());
    }
    if is_web_page(&host) {
        return Err("Las páginas web no se reproducen: pega un enlace directo.".into());
    }
    Ok(url)
}

fn is_web_page(host: &str) -> bool {
    const PAGES: [&str; 11] = [
        "youtube.com",
        "youtu.be",
        "vimeo.com",
        "twitch.tv",
        "dailymotion.com",
        "instagram.com",
        "tiktok.com",
        "twitter.com",
        "x.com",
        "facebook.com",
        "netflix.com",
    ];
    PAGES
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

impl UrlDialog {
    fn count(&self) -> usize {
        self.text.chars().count()
    }
    fn byte_at(&self, i: usize) -> usize {
        self.text
            .char_indices()
            .nth(i)
            .map(|(b, _)| b)
            .unwrap_or(self.text.len())
    }
    fn selection(&self) -> Option<(usize, usize)> {
        let a = self.sel?;
        let (a, b) = (a.min(self.caret), a.max(self.caret));
        (a < b).then_some((a, b))
    }
    fn drop_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            return false;
        };
        let (ba, bb) = (self.byte_at(a), self.byte_at(b));
        self.text.replace_range(ba..bb, "");
        self.caret = a;
        self.sel = None;
        true
    }
    fn insert(&mut self, s: &str) {
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        self.drop_selection();
        let at = self.caret.min(self.count());
        let byte = self.byte_at(at);
        self.text.insert_str(byte, &clean);
        self.caret = at + clean.chars().count();
        self.sel = None;
    }
    fn backspace(&mut self) {
        if self.drop_selection() {
            return;
        }
        if self.caret > 0 {
            let (a, b) = (self.byte_at(self.caret - 1), self.byte_at(self.caret));
            self.text.replace_range(a..b, "");
            self.caret -= 1;
        }
    }
    fn delete(&mut self) {
        if self.drop_selection() {
            return;
        }
        if self.caret < self.count() {
            let (a, b) = (self.byte_at(self.caret), self.byte_at(self.caret + 1));
            self.text.replace_range(a..b, "");
        }
    }
    fn left(&mut self) {
        if let Some(a) = self.sel.take() {
            self.caret = a.min(self.caret);
        } else {
            self.caret = self.caret.saturating_sub(1);
        }
    }
    fn right(&mut self) {
        if let Some(a) = self.sel.take() {
            self.caret = a.max(self.caret);
        } else if self.caret < self.count() {
            self.caret += 1;
        }
    }
    fn home(&mut self) {
        self.caret = 0;
        self.sel = None;
    }
    fn end(&mut self) {
        self.caret = self.count();
        self.sel = None;
    }
    fn select_all(&mut self) {
        self.sel = Some(0);
        self.caret = self.count();
    }
    fn copy(&self) {
        if let Some((a, b)) = self.selection() {
            let (ba, bb) = (self.byte_at(a), self.byte_at(b));
            win::set_clipboard(&self.text[ba..bb]);
        }
    }
    fn cut(&mut self) {
        self.copy();
        self.drop_selection();
    }
}

fn view_selection(view: &UrlView) -> Option<(usize, usize)> {
    let a = view.sel?;
    let (a, b) = (a.min(view.caret), a.max(view.caret));
    (a < b).then_some((a, b))
}

fn text_scroll(g: &Gfx, text: &str, caret: usize, avail: f32) -> f32 {
    let prefix: String = text.chars().take(caret).collect();
    (g.text_width(&prefix, TEXT_SIZE, false) - avail + 2.0).max(0.0)
}

impl App {
    /// Abre el diálogo «Abrir URL» (Ctrl+U o menú contextual).
    pub(crate) fn open_url(&mut self) {
        if self.url.is_some() || self.config.is_some() || self.calidad.is_some() {
            return;
        }
        self.close_popups(0);
        let (r, k, work) = (
            win::window_rect(self.main.h),
            self.main.scale,
            win::monitor(self.main.h).1,
        );
        let n = self.player.settings.recent_urls.len().min(RECENT_SHOWN);
        let (w, h) = ((URL_W * k) as i32, (dialog_height(n) * k) as i32);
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
            "Abrir URL",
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
        URL.set(id(hwnd));
        let mut text = String::new();
        if let Some(c) = win::clipboard() {
            let c = c.trim();
            if c.contains("://") && !c.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
                text = c.chars().take(2048).collect();
            }
        }
        let caret = text.chars().count();
        self.url = Some(UrlDialog {
            w: self.glazed(hwnd, 28.0),
            text,
            caret,
            sel: None,
            error: None,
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

    pub(crate) fn close_url(&mut self) {
        let Some(u) = self.url.take() else { return };
        URL.set(0);
        let h = u.w.h;
        drop(u.w);
        unsafe {
            let _ = DestroyWindow(h);
            if self.opts.activate {
                let _ = SetForegroundWindow(self.focus_window());
            }
        }
    }

    fn open_url_value(&mut self, url: String) {
        let s = &mut self.player.settings;
        s.recent_urls.retain(|x| x != &url);
        s.recent_urls.insert(0, url.clone());
        s.recent_urls.truncate(RECENT_SAVED);
        s.save();
        self.close_url();
        self.player.open(vec![url]);
        self.sync();
    }

    fn submit_url(&mut self) {
        let Some(u) = self.url.as_ref() else { return };
        if u.error.is_some() {
            return;
        }
        let raw = u.text.clone();
        match clean_url(&raw) {
            Ok(url) => self.open_url_value(url),
            Err(e) => {
                if let Some(u) = self.url.as_mut() {
                    u.error = Some(e);
                    u.w.dirty = true;
                }
            }
        }
    }

    fn url_act(&mut self, act: Act) {
        match act {
            Act::UrlCancel | Act::UrlClose => self.close_url(),
            Act::UrlPaste => {
                if let Some(t) = win::clipboard() {
                    if let Some(u) = self.url.as_mut() {
                        u.insert(&t);
                        u.error = None;
                        u.w.dirty = true;
                    }
                }
            }
            Act::UrlPlay => self.submit_url(),
            Act::UrlRecent(i) => {
                if let Some(url) = self.player.settings.recent_urls.get(i).cloned() {
                    self.open_url_value(url);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn url_key(&mut self, k: VIRTUAL_KEY, ctrl: bool) {
        let Some(u) = self.url.as_mut() else { return };
        let (mut go, mut close) = (false, false);
        if ctrl {
            match k {
                VK_V => {
                    if let Some(t) = win::clipboard() {
                        u.insert(&t);
                        u.error = None;
                    }
                }
                VK_A => u.select_all(),
                VK_C => u.copy(),
                VK_X => {
                    u.cut();
                    u.error = None;
                }
                _ => {}
            }
        } else {
            match k {
                VK_ESCAPE => close = true,
                VK_RETURN => go = true,
                VK_BACK => {
                    u.backspace();
                    u.error = None;
                }
                VK_DELETE => {
                    u.delete();
                    u.error = None;
                }
                VK_LEFT => u.left(),
                VK_RIGHT => u.right(),
                VK_HOME => u.home(),
                VK_END => u.end(),
                _ => {}
            }
        }
        u.w.dirty = true;
        if close {
            self.close_url();
        } else if go {
            self.submit_url();
        }
    }

    pub(crate) fn url_char(&mut self, h: isize, c: u32) {
        let Some(u) = self.url.as_mut().filter(|u| id(u.w.h) == h) else {
            return;
        };
        if let Some(ch) = char::from_u32(c) {
            if !ch.is_control() {
                u.insert(&ch.to_string());
                u.error = None;
                u.w.dirty = true;
            }
        }
    }

    pub(crate) fn url_mouse(&mut self, m: Mouse, px: i32, py: i32) {
        let Some((w, _, scale, n)) = self.url.as_ref().map(|u| {
            let (w, h) = u.w.size();
            (
                w,
                h,
                u.w.scale,
                self.player.settings.recent_urls.len().min(RECENT_SHOWN),
            )
        }) else {
            return;
        };
        let (x, y) = (px as f32 / scale, py as f32 / scale);
        let g = geom(w, n);
        let mut action: Option<Act> = None;
        let mut field_click: Option<f32> = None;
        {
            let Some(u) = self.url.as_mut() else { return };
            let moved = (x - u.w.mouse.0).abs() + (y - u.w.mouse.1).abs() > 0.9;
            u.w.mouse = (x, y);
            let hit = u.w.at(x, y);
            match m {
                Mouse::Move => {
                    if moved || u.w.hover != hit.map(|h| h.1) {
                        u.w.hover = hit.map(|h| h.1);
                        u.w.dirty = true;
                    }
                }
                Mouse::Down | Mouse::Double => {
                    u.w.pressed = hit.map(|h| h.1);
                    if let Some((_, act)) = hit {
                        if m == Mouse::Double && act == Act::UrlField {
                            u.select_all();
                            u.w.dirty = true;
                        } else if act == Act::UrlField {
                            field_click = Some(x);
                        }
                    }
                }
                Mouse::Up => {
                    let pressed = u.w.pressed.take();
                    u.w.dirty = true;
                    if let Some(a) = pressed.filter(|a| hit.is_some_and(|h| h.1 == *a)) {
                        action = Some(a);
                    }
                }
                Mouse::Right => {}
            }
        }
        if let Some(x) = field_click {
            let Some(u) = self.url.as_mut() else { return };
            let scroll = text_scroll(&self.gfx, &u.text, u.caret, g.text_w);
            let rel = (x - g.text_x + scroll).max(0.0);
            let chars: Vec<char> = u.text.chars().collect();
            let mut best = (f32::INFINITY, 0usize);
            let mut prefix = String::new();
            for i in 0..=chars.len() {
                let wpx = if i == 0 {
                    0.0
                } else {
                    self.gfx.text_width(&prefix, TEXT_SIZE, false)
                };
                let d = (wpx - rel).abs();
                if d < best.0 {
                    best = (d, i);
                }
                if i < chars.len() {
                    prefix.push(chars[i]);
                }
            }
            u.caret = best.1;
            u.sel = None;
            u.error = None;
            u.w.dirty = true;
        }
        if let Some(a) = action {
            self.url_act(a);
        }
    }
}

fn keycap(g: &Gfx, label: &str, x: f32, y: f32, h: f32) -> f32 {
    let w = g.text_width(label, 10.5, true) + 14.0;
    let a = r(x, y, w, h);
    g.pill(a, 6.0, 0x14FFFFFF);
    g.outline(a, 6.0, 1.0, 0x1FFFFFFF);
    g.text(label, r(x, y, w, h), 10.5, true, Align::Center, 0xFFD8D4DE);
    x + w
}

pub(crate) fn draw_url(
    g: &Gfx,
    w: f32,
    h: f32,
    hover: Option<Act>,
    view: &UrlView,
    recent: &[String],
) -> Vec<(R, Act)> {
    let mut hits = vec![];
    let gm = geom(w, recent.len().min(RECENT_SHOWN));
    let whole = r(0.0, 0.0, w, h);
    g.pill(whole, 28.0, 0xD91D1B22);
    g.outline(whole, 28.0, 1.0, LINE);

    // Cabecera
    let badge = r(PAD, 30.0, 46.0, 46.0);
    g.pill(badge, 16.0, 0x3DF5386A);
    g.outline(badge, 16.0, 1.0, 0x66FF7A9C);
    g.glyph(
        '\u{E774}',
        r(badge.x, badge.y, badge.w, badge.h),
        21.0,
        0xFFFFD0DB,
    );
    let text_w = w - 2.0 * PAD - 61.0 - 44.0;
    g.text(
        "Abrir URL",
        r(PAD + 61.0, 29.0, text_w, 26.0),
        20.0,
        true,
        Align::Left,
        INK,
    );
    g.text(
        "Pega un enlace directo de vídeo o streaming.",
        r(PAD + 61.0, 56.0, text_w, 20.0),
        13.0,
        false,
        Align::Left,
        SOFT,
    );
    g.pill(
        gm.close,
        17.0,
        if hover == Some(Act::UrlClose) {
            0x33FFFFFF
        } else {
            0x1AFFFFFF
        },
    );
    g.glyph('\u{E8BB}', gm.close, 12.0, INK);
    hits.push((gm.close, Act::UrlClose));

    // Campo de texto
    let err = view.error.is_some();
    g.pill(gm.field, 17.0, 0x8C0A0910);
    g.outline(gm.field, 17.0, 1.5, if err { 0xFFFF6B85 } else { ACCENT });
    g.glyph(
        '\u{E71B}',
        r(gm.field.x + 15.0, gm.field.y, 18.0, gm.field.h),
        16.0,
        0xFFFF9DB6,
    );
    let area = r(gm.text_x, gm.field.y + 4.0, gm.text_w, gm.field.h - 8.0);
    let scroll = text_scroll(g, &view.text, view.caret, gm.text_w);
    let shown_x = gm.text_x - scroll;
    g.clip(area, || {
        if let Some((a, b)) = view_selection(view) {
            let pa: String = view.text.chars().take(a).collect();
            let pb: String = view.text.chars().take(b).collect();
            let xa = gm.text_x + g.text_width(&pa, TEXT_SIZE, false) - scroll;
            let xb = gm.text_x + g.text_width(&pb, TEXT_SIZE, false) - scroll;
            let (l, rr) = (xa.max(area.x), xb.min(area.x + area.w));
            if rr > l {
                g.pill(r(l, gm.field.y + 17.0, rr - l, 24.0), 5.0, 0x55F5386A)
            }
        }
        if view.text.is_empty() {
            g.text(
                "https://…",
                r(shown_x, gm.field.y, gm.text_w, gm.field.h),
                TEXT_SIZE,
                false,
                Align::Left,
                0xFF918B9C,
            );
        } else {
            g.text(
                &view.text,
                r(shown_x, gm.field.y, 4000.0, gm.field.h),
                TEXT_SIZE,
                false,
                Align::Left,
                INK,
            );
        }
        if view_selection(view).is_none() {
            let prefix: String = view.text.chars().take(view.caret).collect();
            let cx = shown_x + g.text_width(&prefix, TEXT_SIZE, false);
            g.pill(
                r(cx, gm.field.y + (gm.field.h - 21.0) / 2.0, 1.6, 21.0),
                0.8,
                INK,
            );
        }
    });
    hits.push((gm.field, Act::UrlField));

    // Pegar
    g.pill(
        gm.paste,
        12.0,
        if hover == Some(Act::UrlPaste) {
            0x33FFFFFF
        } else {
            0x1AFFFFFF
        },
    );
    g.outline(gm.paste, 12.0, 1.0, LINE);
    g.glyph(
        '\u{E77F}',
        r(gm.paste.x + 10.0, gm.paste.y, 16.0, gm.paste.h),
        12.0,
        SOFT,
    );
    g.text(
        "Pegar",
        r(gm.paste.x + 29.0, gm.paste.y, gm.paste.w - 34.0, gm.paste.h),
        12.0,
        true,
        Align::Left,
        INK,
    );
    hits.push((gm.paste, Act::UrlPaste));

    // Aviso o ayuda, y atajo de pegado
    let meta = r(PAD, gm.meta_y, w - 2.0 * PAD, 18.0);
    if let Some(e) = &view.error {
        g.circle(meta.x + 7.5, meta.y + 9.0, 7.0, Paint::Fill, 0xFFFF5C7A);
        g.text(
            "!",
            r(meta.x, meta.y, 15.0, 18.0),
            10.5,
            true,
            Align::Center,
            0xFF1D1B22,
        );
        g.text(
            e,
            r(meta.x + 18.0, meta.y, meta.w - 180.0, 18.0),
            12.0,
            false,
            Align::Left,
            0xFFFFA3B8,
        );
    } else {
        g.text(
            "HTTPS, HLS, DASH o RTSP · enlaces directos",
            r(meta.x, meta.y, meta.w - 170.0, 18.0),
            11.5,
            false,
            Align::Left,
            0xFFA9A4B3,
        );
    }
    g.text(
        "Ctrl + V para pegar",
        r(meta.x + meta.w - 150.0, meta.y, 150.0, 18.0),
        11.5,
        false,
        Align::Right,
        0xFFA9A4B3,
    );

    // Recientes
    if let Some(first) = gm.rows.first() {
        g.text(
            "RECIENTES",
            r(PAD, first.y - 24.0, 200.0, 16.0),
            11.0,
            true,
            Align::Left,
            0xFFA9A4B3,
        );
        for (i, row) in gm.rows.iter().enumerate() {
            let Some(url) = recent.get(i) else { break };
            let on = hover == Some(Act::UrlRecent(i));
            g.pill(*row, 13.0, if on { 0x26FFFFFF } else { 0x0BFFFFFF });
            g.outline(*row, 13.0, 1.0, LINE);
            g.glyph('\u{E774}', r(row.x + 13.0, row.y, 16.0, row.h), 13.0, ROSE);
            let label = player::display(url);
            let (host, path) = match label.split_once('/') {
                Some((h0, p)) => (h0.to_string(), format!("/{p}")),
                None => (label, String::new()),
            };
            let avail = row.w - 50.0;
            let hw = g.text_width(&host, 12.5, true);
            g.text(
                &host,
                r(row.x + 36.0, row.y, (hw + 2.0).min(avail), row.h),
                12.5,
                true,
                Align::Left,
                INK,
            );
            if !path.is_empty() && hw + 6.0 < avail {
                g.text(
                    &path,
                    r(row.x + 36.0 + hw + 2.0, row.y, avail - hw - 6.0, row.h),
                    12.5,
                    false,
                    Align::Left,
                    0xFFB8B3C2,
                );
            }
            hits.push((*row, Act::UrlRecent(i)));
        }
    }

    // Pie: atajos y botones
    let foot_y = gm.cancel.y;
    let mut x = PAD;
    x = keycap(g, "Enter", x, foot_y + 12.0, 18.0) + 6.0;
    let t1 = "reproducir";
    let w1 = g.text_width(t1, 11.5, false);
    g.text(
        t1,
        r(x, foot_y, w1 + 2.0, 42.0),
        11.5,
        false,
        Align::Left,
        0xFFA9A4B3,
    );
    x += w1 + 9.0;
    x = keycap(g, "Esc", x, foot_y + 12.0, 18.0) + 6.0;
    let t2 = "cerrar";
    let w2 = g.text_width(t2, 11.5, false);
    g.text(
        t2,
        r(x, foot_y, w2 + 2.0, 42.0),
        11.5,
        false,
        Align::Left,
        0xFFA9A4B3,
    );

    let c_on = hover == Some(Act::UrlCancel);
    g.pill(gm.cancel, 21.0, if c_on { 0x2EFFFFFF } else { 0x14FFFFFF });
    g.outline(gm.cancel, 21.0, 1.0, LINE);
    g.text("Cancelar", gm.cancel, 13.0, true, Align::Center, INK);
    hits.push((gm.cancel, Act::UrlCancel));

    let p_on = hover == Some(Act::UrlPlay) && !err;
    g.pill(
        gm.play,
        21.0,
        if err {
            0x4DF5386A
        } else if p_on {
            0xFFFF5C86
        } else {
            ACCENT
        },
    );
    g.outline(
        gm.play,
        21.0,
        1.0,
        if err { 0x1AFFFFFF } else { 0x33FFFFFF },
    );
    let col = if err { 0x80FFFFFF } else { 0xFFFFFFFF };
    let label = "Reproducir";
    let tw = g.text_width(label, 13.0, true);
    let start = gm.play.x + (gm.play.w - (19.0 + tw)) / 2.0;
    g.glyph('\u{E768}', r(start, gm.play.y, 12.0, gm.play.h), 11.0, col);
    g.text(
        label,
        r(start + 19.0, gm.play.y, tw + 4.0, gm.play.h),
        13.0,
        true,
        Align::Left,
        col,
    );
    if !err {
        hits.push((gm.play, Act::UrlPlay));
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enlaces_directos() {
        assert_eq!(
            clean_url("https://cdn.ejemplo.com/costa-norte.m3u8").unwrap(),
            "https://cdn.ejemplo.com/costa-norte.m3u8"
        );
        assert_eq!(
            clean_url("ejemplo.com/video.mp4").unwrap(),
            "https://ejemplo.com/video.mp4"
        );
        assert_eq!(
            clean_url("rtsp://camara.local:554/stream").unwrap(),
            "rtsp://camara.local:554/stream"
        );
        assert!(clean_url("https://phishing.example@youtube.com/watch?v=x")
            .unwrap_err()
            .contains("páginas web"));
    }

    #[test]
    fn enlaces_invalidos() {
        assert!(clean_url("").is_err());
        assert!(clean_url("hola mundo").is_err());
        assert!(clean_url("hola").is_err());
        assert!(clean_url("javascript:alert(1)").is_err());
        assert!(clean_url("https://www.youtube.com/watch?v=abc")
            .unwrap_err()
            .contains("páginas web"));
        assert!(clean_url("https://youtu.be/abc").is_err());
    }

    #[test]
    fn edicion_basica() {
        let mut u = UrlDialog {
            w: Win::new(HWND::default()),
            text: "hola".into(),
            caret: 4,
            sel: None,
            error: None,
        };
        u.insert(" mundo");
        assert_eq!(u.text, "hola mundo");
        u.backspace();
        u.left();
        u.left();
        u.delete();
        assert_eq!(u.text, "hola mud");
        u.select_all();
        u.insert("x");
        assert_eq!(u.text, "x");
    }
}
