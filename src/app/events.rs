//! Cola de eventos, ventana de Windows, teclado, ratón y menús.
use super::overlay::{popup_rows, tip, under};
use super::*;

pub fn send(ev: Ev) {
    QUEUE.with(|q| q.borrow_mut().push_back(ev));
    loop {
        let busy = APP.with(|a| {
            let Ok(mut a) = a.try_borrow_mut() else {
                return true;
            };
            let Some(app) = a.as_mut() else {
                QUEUE.with(|q| q.borrow_mut().clear());
                return true;
            };
            while let Some(ev) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
                app.handle(ev)
            }
            app.redraw();
            false
        });
        if busy {
            return;
        }
        // Los diálogos tienen su propio bucle de mensajes: se abren con el estado libre.
        for (owner, what) in LATER.take() {
            let files = win::ask(owner, what);
            QUEUE.with(|q| q.borrow_mut().push_back(Ev::Asked(what, files)));
        }
        if QUEUE.with(|q| q.borrow().is_empty()) {
            return;
        }
    }
}

/// Acceso al estado desde fuera; se usa en las pruebas.
pub fn with<T>(f: impl FnOnce(&mut App) -> T) -> T {
    let t = APP.with(|a| f(a.borrow_mut().as_mut().expect("app")));
    send(Ev::Layout);
    t
}

fn xy(l: LPARAM) -> (i32, i32) {
    (
        (l.0 & 0xFFFF) as i16 as i32,
        ((l.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

/// Ajusta el rectángulo mientras se arrastra un borde; el lado opuesto no se mueve.
fn keep_ratio(a: &mut RECT, edge: u32, k: f32, work: RECT) {
    let (left, top) = (
        matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT),
        matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT),
    );
    let (w, h) = (a.right - a.left, a.bottom - a.top);
    let from_height = (h as f32 * 16.0 / 9.0).round() as i32;
    let w = match edge {
        WMSZ_LEFT | WMSZ_RIGHT => w,
        WMSZ_TOP | WMSZ_BOTTOM => from_height,
        _ => w.max(from_height),
    };
    let w = w
        .min(fit_width(work.right - work.left, work.bottom - work.top, k))
        .max((MIN_WIDTH * k) as i32);
    let h = height_for(w);
    if left {
        a.left = a.right - w
    } else {
        a.right = a.left + w
    }
    if top {
        a.top = a.bottom - h
    } else {
        a.bottom = a.top + h
    }
}

pub(super) unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let me = id(h);
    let def = || DefWindowProcW(h, msg, wp, lp);
    let (main, over, config, url, calidad) = (
        MAIN.get() == me,
        OVERLAY.get() == me,
        CONFIG.get() == me,
        URL.get() == me,
        CALIDAD.get() == me,
    );
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 => {
            if main && IsZoomed(h).as_bool() && !FULL.get() {
                *(lp.0 as *mut RECT) = win::monitor(h).1
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let k = GetDpiForWindow(h) as f32 / 96.0;
            let (r, (sx, sy)) = (win::window_rect(h), xy(lp));
            let (x, y, ww, hh) = (
                (sx - r.left) as f32 / k,
                (sy - r.top) as f32 / k,
                (r.right - r.left) as f32 / k,
                (r.bottom - r.top) as f32 / k,
            );
            if main && !IsZoomed(h).as_bool() && !FULL.get() {
                const M: f32 = 6.0;
                let (l, rr, t, b) = (x < M, x >= ww - M, y < M, y >= hh - M);
                let hit = match (l, rr, t, b) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT,
                    (_, true, ..) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (.., true) => HTBOTTOM,
                    _ => HTCLIENT,
                };
                if hit != HTCLIENT {
                    return LRESULT(hit as _);
                }
            }
            if over
                && !IsWindowVisible(hwnd(MAIN.get())).as_bool()
                && !OVER_HITS.with(|h| h.borrow().iter().any(|a| a.has(x, y)))
            {
                return LRESULT(HTTRANSPARENT as _);
            }
            return LRESULT(if (config || url || calidad) && y < 56.0 && x < ww - 64.0 {
                HTCAPTION
            } else {
                HTCLIENT
            } as _);
        }
        WM_GETMINMAXINFO if main => {
            let k = GetDpiForWindow(h) as f32 / 96.0;
            let m = &mut *(lp.0 as *mut MINMAXINFO);
            let w = (MIN_WIDTH * k) as i32;
            m.ptMinTrackSize = POINT {
                x: w,
                y: height_for(w),
            };
            return LRESULT(0);
        }
        WM_SIZING if main => {
            keep_ratio(
                &mut *(lp.0 as *mut RECT),
                wp.0 as u32,
                GetDpiForWindow(h) as f32 / 96.0,
                win::monitor(h).1,
            );
            return LRESULT(1);
        }
        // Cubre lo que no pasa por arrastrar un borde, como acoplar la ventana a un lado de la pantalla.
        WM_WINDOWPOSCHANGING if main => {
            let r = def();
            let p = &mut *(lp.0 as *mut WINDOWPOS);
            if p.flags.0 & SWP_NOSIZE.0 == 0
                && !FULL.get()
                && !IsZoomed(h).as_bool()
                && !IsIconic(h).as_bool()
            {
                let k = GetDpiForWindow(h) as f32 / 96.0;
                p.cx = fit_width(p.cx, p.cy, k);
                p.cy = height_for(p.cx);
            }
            return r;
        }
        // Mantiene encendido Mica aunque la ventana no tenga el foco.
        WM_NCACTIVATE => return DefWindowProcW(h, msg, WPARAM(1), LPARAM(-1)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(h, None);
            send(Ev::Paint(me));
            return LRESULT(0);
        }
        WM_SETCURSOR if over && (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            SetCursor(
                CURSOR
                    .get()
                    .map(|c| LoadCursorW(None, c).unwrap_or_default())
                    .unwrap_or_default(),
            );
            return LRESULT(1);
        }
        // Con vídeo el teclado se queda en la ventana principal; sin él, la barra es la única ventana activable.
        WM_MOUSEACTIVATE
            if !(main || config || url || calidad)
                && !(over && !IsWindowVisible(hwnd(MAIN.get())).as_bool()) =>
        {
            return LRESULT(MA_NOACTIVATE as _)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            send(Ev::Inactive);
            return def();
        }
        WM_NCLBUTTONDOWN => {
            send(Ev::Inactive);
            return def();
        }
        WM_KEYDOWN => {
            send(Ev::Key(me, wp.0 as u16));
            return LRESULT(0);
        }
        WM_CHAR => {
            send(Ev::Char(me, wp.0 as u32));
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP => {
            let (x, y) = xy(lp);
            if msg == WM_MOUSEMOVE {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                });
            }
            send(Ev::Mouse(
                me,
                match msg {
                    WM_MOUSEMOVE => Mouse::Move,
                    WM_LBUTTONDOWN => Mouse::Down,
                    WM_LBUTTONUP => Mouse::Up,
                    WM_LBUTTONDBLCLK => Mouse::Double,
                    _ => Mouse::Right,
                },
                x,
                y,
            ));
            return LRESULT(0);
        }
        WM_CAPTURECHANGED if calidad => {
            send(Ev::CaptureLost(me));
            return LRESULT(0);
        }
        WM_NCMOUSEMOVE | WM_MOUSELEAVE => {
            send(Ev::Leave(me));
            return def();
        }
        WM_MOUSEWHEEL => {
            send(Ev::Wheel(me, ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0));
            return LRESULT(0);
        }
        WM_EXITSIZEMOVE if main => {
            send(Ev::Sized);
            return LRESULT(0);
        }
        WM_SETFOCUS if config => {
            send(Ev::Focus(me));
            return LRESULT(0);
        }
        WM_TIMER => {
            send(Ev::Timer(wp.0));
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGED => {
            let r = def();
            send(if main { Ev::Layout } else { Ev::Resized(me) });
            return r;
        }
        WM_DPICHANGED => {
            let r = *(lp.0 as *const RECT);
            send(Ev::Scale(me, (wp.0 & 0xFFFF) as f32 / 96.0));
            let _ = SetWindowPos(
                h,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            return LRESULT(0);
        }
        WM_DROPFILES => {
            send(Ev::Drop(me, win::dropped(HDROP(wp.0 as _))));
            return LRESULT(0);
        }
        // Otro VibePlayer recién abierto entrega sus archivos a esta ventana.
        WM_COPYDATA if main => {
            let d = &*(lp.0 as *const COPYDATASTRUCT);
            if d.dwData != LAUNCH || d.cbData > 1 << 20 {
                return LRESULT(0);
            }
            if !READY.get() {
                return LRESULT(0);
            }
            let bytes = if d.cbData == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize)
            };
            let Ok(files) = serde_json::from_slice(bytes) else {
                return LRESULT(0);
            };
            send(Ev::Launched(files));
            return LRESULT(1);
        }
        WM_CLOSE => {
            send(Ev::Close(me));
            return LRESULT(0);
        }
        WM_ENGINE => {
            loop {
                let Some(ev) = FROM_ENGINE.lock().unwrap().pop_front() else {
                    break;
                };
                send(ev)
            }
            return LRESULT(0);
        }
        _ => {}
    }
    def()
}

impl Popup {
    pub(crate) fn height(i: &Item) -> f32 {
        if i.line {
            9.0
        } else {
            28.0
        }
    }
    pub(crate) fn total(items: &[Item]) -> f32 {
        items.iter().map(Self::height).sum::<f32>() + 2.0 * POP
    }
    pub(crate) fn row(&self, n: usize) -> R {
        popup_rows(self, self.w.size().0)[n]
    }
    pub(crate) fn find(&self, y: f32) -> Option<usize> {
        (0..self.items.len())
            .find(|n| {
                let a = self.row(*n);
                y >= a.y && y < a.y + a.h
            })
            .filter(|n| self.items[*n].on)
    }
}

impl App {
    fn handle(&mut self, ev: Ev) {
        match ev {
            Ev::Engine(Ok(m)) => {
                self.player.ready(m);
                self.sync()
            }
            Ev::Engine(Err(e)) => {
                win::error(&format!(
                    "VibePlayer no pudo iniciar el motor de video.\n\n{e}"
                ));
                self.quit()
            }
            Ev::Mpv(m) => {
                if let Some(q) = &mut self.calidad {
                    if !self.player.exp_compare {
                        q.w.dirty = true;
                    }
                }
                if self.player.on(m) {
                    if self.panel || self.osd.is_some() {
                        self.over.dirty = true
                    }
                    self.sync()
                }
                if std::mem::take(&mut self.player.opened) {
                    if self.player.exp_compare || self.compare.is_some() {
                        self.stop_split_compare();
                    }
                    if self.player.exp_perf_level != 0 {
                        self.player.exp_perf_level = 0;
                        self.player.apply();
                    }
                    self.perf_last = None;
                    self.perf_good = 0;
                    self.show_panel();
                    if self.player.settings.play_fullscreen && !FULL.get() {
                        self.fullscreen()
                    }
                }
            }
            Ev::Timer(t) => self.timer(t),
            Ev::Layout => self.layout(),
            Ev::Length(f, t) => {
                self.lengths.insert(f, Some(t));
                if let Some(l) = &mut self.list {
                    l.w.dirty = true
                }
            }
            Ev::Paint(h) => {
                if let Some(w) = self.win(h) {
                    w.dirty = true
                }
            }
            Ev::Resized(h) => {
                if let Some(w) = self.win(h) {
                    w.dirty = true
                }
            }
            Ev::Scale(h, k) => {
                if let Some(w) = self.win(h) {
                    w.scale = k;
                    w.dirty = true
                }
                if h == id(self.main.h) {
                    self.over.scale = k;
                    self.over.dirty = true
                }
            }
            Ev::Drop(h, f) => {
                if self.config.is_none() && self.url.is_none() && self.calidad.is_none() {
                    if self.list.as_ref().is_some_and(|l| id(l.w.h) == h) {
                        self.player.add(f)
                    } else {
                        self.player.open(f)
                    }
                    self.sync()
                }
            }
            Ev::Asked(what, f) => {
                if let Some(first) = f.first().cloned() {
                    match what {
                        Ask::Open => self.player.open(f),
                        Ask::Add => self.player.add(f),
                        Ask::Subtitle => self.player.add_subtitle(&first),
                        Ask::Folder => self.edit(|s| s.capture_folder = first),
                    }
                    self.sync()
                }
            }
            Ev::Inactive => {
                if !(self.player.exp_compare && self.compare.is_some()) {
                    self.close_popups(0);
                    self.cal_compare(false);
                }
            }
            Ev::CaptureLost(h) => {
                if !(self.player.exp_compare && self.compare.is_some()) {
                    self.mouse(h, Mouse::Up, 0, 0);
                }
            }
            // Se guarda al soltar el borde, sin esperar al cierre. Con la configuración abierta aún hay cambios sin aceptar.
            Ev::Sized => {
                self.keep_size();
                if self.config.is_none() {
                    self.player.settings.save()
                }
            }
            Ev::Launched(files) => {
                // Al abrir varios archivos a la vez, Windows inicia un programa por cada uno: el primero se reproduce y el resto va a la lista.
                if !files.is_empty() && self.url.is_some() {
                    self.close_url();
                }
                if !files.is_empty() && self.calidad.is_some() {
                    self.close_calidad();
                }
                let burst =
                    self.launched.elapsed().as_millis() < 1000 && self.player.index.is_some();
                self.launched = std::time::Instant::now();
                if burst {
                    let new = files
                        .into_iter()
                        .filter(|f| !self.player.items.iter().any(|i| i.eq_ignore_ascii_case(f)))
                        .collect();
                    self.player.add(new);
                    if let Some(l) = &mut self.list {
                        l.w.dirty = true
                    }
                } else if !files.is_empty() {
                    self.player.open(files)
                }
                unsafe {
                    if IsIconic(self.main.h).as_bool() {
                        let _ = ShowWindow(self.main.h, SW_RESTORE);
                    }
                    if self.opts.activate {
                        let _ = SetForegroundWindow(self.focus_window());
                    }
                }
                self.sync();
            }
            Ev::Focus(_) => self.refresh_defaults(),
            Ev::Update(s) => {
                self.update = s;
                self.over.dirty = true;
                if let Some(c) = &mut self.config {
                    c.w.dirty = true
                }
            }
            Ev::Close(h) => {
                if self.url.as_ref().is_some_and(|u| id(u.w.h) == h) {
                    self.close_url()
                } else if self.calidad.as_ref().is_some_and(|q| id(q.w.h) == h) {
                    self.close_calidad()
                } else if self.config.as_ref().is_some_and(|c| id(c.w.h) == h) {
                    self.close_config(false)
                } else if self.list.as_ref().is_some_and(|l| id(l.w.h) == h) {
                    self.toggle_list()
                } else {
                    self.quit()
                }
            }
            Ev::Leave(h) => {
                if let Some(w) = self.win(h) {
                    if w.hover.take().is_some() {
                        w.dirty = true
                    }
                }
                if h == id(self.over.h) {
                    self.tip = None;
                    self.tip_on = false;
                    if !self.busy() && !self.on_list() {
                        self.hide_panel()
                    }
                }
            }
            Ev::Wheel(_, d) => {
                if let Some(p) = self.popups.last_mut() {
                    let max = (Popup::total(&p.items) - p.w.size().1).max(0.0);
                    p.scroll = (p.scroll - d * 60.0).clamp(0.0, max);
                    p.w.dirty = true;
                } else if self.config.is_some() || self.url.is_some() || self.calidad.is_some() {
                } else if let Some(l) = self.list.as_mut().filter(|l| under(l.w.h)) {
                    let max = (self.player.items.len() as f32 * LIST_ROW
                        - (l.w.size().1 - LIST_HEAD - 10.0))
                        .max(0.0);
                    l.scroll = (l.scroll - d * 72.0).clamp(0.0, max);
                    l.w.dirty = true;
                } else {
                    self.step_volume(d.signum() as f64 * 5.0)
                }
            }
            Ev::Key(h, k) => self.key(h, k),
            Ev::Mouse(h, m, x, y) => self.mouse(h, m, x, y),
            Ev::Char(h, c) => self.url_char(h, c),
        }
    }

    pub fn key(&mut self, from: isize, k: u16) {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
        if unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 } && VIRTUAL_KEY(k) != VK_TAB {
            return;
        }
        self.shortcut(from, k, ctrl)
    }

    pub fn shortcut(&mut self, from: isize, k: u16, ctrl: bool) {
        let vk = VIRTUAL_KEY(k);
        if self.player.exp_compare && self.compare.is_some() {
            if vk == VK_ESCAPE {
                self.cal_compare(false);
            }
            return;
        }
        if self.calidad.is_some() {
            if self.calidad.as_ref().is_some_and(|q| id(q.w.h) == from)
                && matches!(vk, VK_ESCAPE | VK_RETURN)
            {
                self.close_calidad();
            }
            return;
        }
        if self.url.is_some() {
            if self.url.as_ref().is_some_and(|u| id(u.w.h) == from) {
                self.url_key(vk, ctrl);
            }
            return;
        }
        if !self.popups.is_empty() {
            return self.popup_key(vk);
        }
        if self.config.is_some() {
            if self.config.as_ref().is_some_and(|c| id(c.w.h) == from) {
                self.config_key(vk)
            }
            return;
        }
        let step = self.player.settings.step_seconds();
        match (ctrl, vk) {
            (true, VK_O) => self.ask(Ask::Open),
            (true, VK_U) => self.open_url(),
            (true, VK_S) => self.open_config(),
            (true, _) => return,
            (_, VK_SPACE) => {
                if !self.player.loaded && self.player.items.is_empty() {
                    self.ask(Ask::Open)
                } else {
                    self.player.toggle()
                }
            }
            (_, VK_S) => self.player.stop(),
            (_, VK_PRIOR) => self.player.previous(),
            (_, VK_NEXT) => self.player.next(),
            (_, VK_LEFT) => self.player.seek(-step),
            (_, VK_RIGHT) => self.player.seek(step),
            (_, VK_UP) => self.step_volume(5.0),
            (_, VK_DOWN) => self.step_volume(-5.0),
            (_, VK_OEM_PERIOD) => self.player.frame(),
            (_, VK_RETURN) | (_, VK_F) => {
                if self.player.loaded {
                    self.fullscreen()
                }
            }
            (_, VK_ESCAPE) => {
                if FULL.get() && self.player.loaded {
                    self.fullscreen()
                }
            }
            (_, VK_I) => self.toggle_info(),
            (_, VK_R) => self.player.rotate(),
            (_, VK_M) => self.player.toggle_mute(),
            (_, VK_L) => self.toggle_list(),
            (_, VK_C) => self.player.capture(),
            (_, VK_V) => self.player.toggle_subs(),
            (_, VK_APPS) => self.menu(None),
            _ => return,
        }
        self.sync();
    }

    pub fn mouse(&mut self, h: isize, m: Mouse, px: i32, py: i32) {
        if self.player.exp_compare && self.compare.is_some() {
            // La comparación es un interruptor: solo responde su botón del overlay. Cualquier
            // otro clic no la cierra; hay que volver a pulsar el interruptor (o pulsar Esc).
            if id(self.over.h) != h {
                return;
            }
            let (x, y) = (px as f32 / self.over.scale, py as f32 / self.over.scale);
            self.over.mouse = (x, y);
            let hit = self.over.at(x, y);
            match m {
                Mouse::Move => {
                    let at = hit.map(|h| h.1);
                    if self.over.hover != at {
                        self.over.hover = at;
                        self.over.dirty = true;
                    }
                    CURSOR.set(Some(IDC_ARROW));
                }
                Mouse::Down | Mouse::Double => {
                    if hit.map(|h| h.1) == Some(Act::CalidadCompare) {
                        self.over.pressed = Some(Act::CalidadCompare);
                        self.over.dirty = true;
                        unsafe {
                            SetCapture(self.over.h);
                        }
                    }
                }
                Mouse::Up => {
                    let pressed = self.over.pressed.take();
                    self.over.dirty = true;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if pressed == Some(Act::CalidadCompare)
                        && hit.map(|h| h.1) == Some(Act::CalidadCompare)
                    {
                        self.act(Act::CalidadCompare);
                    }
                }
                Mouse::Right => {}
            }
            return;
        }
        if let Some(q) = self.calidad.as_ref() {
            if id(q.w.h) == h {
                return self.calidad_mouse(m, px, py);
            }
            if m != Mouse::Move {
                unsafe {
                    let _ = SetForegroundWindow(q.w.h);
                }
            }
            return;
        }
        if let Some(u) = self.url.as_ref() {
            if id(u.w.h) == h {
                return self.url_mouse(m, px, py);
            }
            if m != Mouse::Move {
                unsafe {
                    let _ = SetForegroundWindow(u.w.h);
                }
            }
            return;
        }
        if let Some(n) = self.popups.iter().position(|p| id(p.w.h) == h) {
            return self.popup_mouse(n, m, py);
        }
        if m != Mouse::Move && m != Mouse::Up && !self.popups.is_empty() {
            return self.close_popups(0);
        }
        if let Some(c) = self.config.as_ref().filter(|c| id(c.w.h) != h) {
            // La configuración es modal: un clic fuera la trae al frente.
            if m != Mouse::Move {
                unsafe {
                    let _ = SetForegroundWindow(c.w.h);
                }
            }
            return;
        }
        let (is_over, is_list) = (
            id(self.over.h) == h,
            self.list.as_ref().is_some_and(|l| id(l.w.h) == h),
        );
        let Some(w) = self.win(h) else { return };
        let (x, y) = (px as f32 / w.scale, py as f32 / w.scale);
        let moved = (x - w.mouse.0).abs() + (y - w.mouse.1).abs() > 0.9;
        w.mouse = (x, y);
        let hit = w.at(x, y);
        let slide = w
            .pressed
            .filter(|a| a.slider())
            .and_then(|a| w.hits.iter().find(|(_, b)| *b == a).copied());
        match m {
            Mouse::Move => {
                if w.hover != hit.map(|h| h.1)
                    || hit.is_some_and(|h| h.1.slider())
                    || slide.is_some()
                {
                    w.hover = hit.map(|h| h.1);
                    w.dirty = true
                }
                if let Some((a, s)) = slide {
                    return self.slide(s, a, x, true);
                }
                if is_list && moved {
                    self.show_panel()
                }
                if !is_over {
                    return;
                }
                if moved {
                    self.show_panel();
                    self.hint(hit)
                }
                if self.down.is_none() {
                    CURSOR.set(Some(match self.edge(x, y) {
                        HTLEFT | HTRIGHT => IDC_SIZEWE,
                        HTTOP | HTBOTTOM => IDC_SIZENS,
                        HTBOTTOMLEFT | HTTOPRIGHT => IDC_SIZENESW,
                        HTBOTTOMRIGHT | HTTOPLEFT => IDC_SIZENWSE,
                        _ => IDC_ARROW,
                    }));
                } else if let Some((dx, dy)) =
                    self.down.filter(|_| !FULL.get() && self.player.loaded)
                {
                    if (x - dx).abs() + (y - dy).abs() > 5.0 {
                        self.down = None;
                        self.native(HTCAPTION)
                    }
                }
            }
            Mouse::Down | Mouse::Double => {
                if is_over {
                    unsafe {
                        if GetForegroundWindow() != self.focus_window() && self.opts.activate {
                            let _ = SetForegroundWindow(self.focus_window());
                        }
                    }
                    let e = if self.player.loaded {
                        self.edge(x, y)
                    } else {
                        0
                    };
                    if e != 0 {
                        return self.native(e);
                    }
                }
                if is_over && hit.is_some_and(|h| h.1.still()) {
                    // El panel hace de barra de título: se arrastra, y con doble clic se maximiza.
                    if m == Mouse::Double {
                        self.down = None;
                        if self.player.loaded {
                            return self.maximize();
                        }
                        return;
                    }
                    self.down = Some((x, y));
                    unsafe {
                        SetCapture(self.over.h);
                    }
                } else if let Some((a, act)) = hit {
                    if m == Mouse::Double && is_list {
                        if let Act::ListRow(i) = act {
                            self.player.go(i);
                            return self.sync();
                        }
                    }
                    let w = self.win(h).unwrap();
                    w.pressed = Some(act);
                    unsafe {
                        SetCapture(w.h);
                    }
                    if act.slider() {
                        self.slide(act, a, x, true)
                    }
                } else if is_over {
                    if self.open != Open::None {
                        self.open = Open::None;
                        self.over.dirty = true;
                        return;
                    }
                    if m == Mouse::Double {
                        self.down = None;
                        if self.player.loaded {
                            return self.fullscreen();
                        }
                        return;
                    }
                    self.down = Some((x, y));
                    unsafe {
                        SetCapture(self.over.h);
                    }
                }
            }
            Mouse::Up => {
                let pressed = w.pressed.take();
                w.dirty = true;
                self.down = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some((a, s)) = slide {
                    self.slide(s, a, x, false)
                } else if let Some(a) = pressed.filter(|a| hit.is_some_and(|h| h.1 == *a)) {
                    self.act(a)
                }
            }
            Mouse::Right => {
                if is_over {
                    // Con el foco en la ventana, el menú se cierra al pulsar en otra aplicación.
                    unsafe {
                        if self.opts.activate {
                            let _ = SetForegroundWindow(self.focus_window());
                        }
                    }
                    self.menu(Some((x, y)))
                }
            }
        }
    }

    fn edge(&self, x: f32, y: f32) -> u32 {
        if !self.player.loaded || FULL.get() || unsafe { IsZoomed(self.main.h).as_bool() } {
            return 0;
        }
        const M: f32 = 6.0;
        let (w, h) = self.over.size();
        match (x < M, x > w - M, y < M, y > h - M) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (_, _, true, _) => HTTOP,
            (.., true) => HTBOTTOM,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            _ => 0,
        }
    }

    /// Mueve o cambia de tamaño la ventana como si se hubiera pulsado su borde.
    fn native(&self, hit: u32) {
        unsafe {
            let _ = ReleaseCapture();
            let _ = PostMessageW(self.main.h, WM_NCLBUTTONDOWN, WPARAM(hit as _), LPARAM(0));
        }
    }

    fn slide(&mut self, s: Act, a: R, x: f32, dragging: bool) {
        let t = ((x - a.x) / a.w).clamp(0.0, 1.0) as f64;
        match s {
            Act::Seek => {
                let to = t * self.player.duration;
                self.player.time = to;
                self.player.seek_to(to, dragging)
            }
            Act::Volume => self.player.set_volume((t * 100.0).round()),
            Act::Slide(c, i) => {
                self.delay(c, i, ((t * 4000.0 - 2000.0) / 50.0).round() as i32 * 50)
            }
            _ => {}
        }
        self.over.dirty = true;
    }

    fn hint(&mut self, hit: Option<(R, Act)>) {
        let new = hit
            .filter(|h| self.popups.is_empty() && !tip(h.1).is_empty())
            .map(|h| (h.1, h.0));
        if new.map(|n| n.0) != self.tip.map(|n| n.0) {
            self.tip = new;
            self.tip_on = false;
            self.over.dirty = true;
            if new.is_some() {
                self.after(T_TIP, 500)
            }
        }
    }

    pub fn menu(&mut self, at: Option<(f32, f32)>) {
        self.close_popups(0);
        let p = &self.player;
        let on = p.loaded;
        let tracks = if on { p.tracks() } else { vec![] };
        let of = |k: &str| {
            tracks
                .iter()
                .filter(|t| t.kind == k)
                .map(|t| Item {
                    checked: t.selected,
                    ..item(&t.label, "", true, Cmd::Track(k.into(), t.id.clone()))
                })
                .collect::<Vec<_>>()
        };
        let mut subs = of("sub");
        if on {
            subs.push(item("Cargar desde archivo…", "", true, Cmd::LoadSub))
        }
        let chapters = if on { p.chapters() } else { vec![] };
        let mut s = p.settings.clone();
        let boosts = BOOSTS
            .iter()
            .enumerate()
            .map(|(i, (t, get))| Item {
                checked: *get(&mut s),
                ..item(t, "", true, Cmd::Do(Act::Boost(i)))
            })
            .collect();
        let exp_items = {
            let current = p.settings.exp_profile();
            let mut v = vec![
                item("Abrir calidad…", "", true, Cmd::Do(Act::Boosts)),
                line(),
            ];
            for (i, name) in settings::EXP_PROFILES.iter().enumerate() {
                v.push(Item {
                    checked: current == Some(i),
                    ..item(name, "", true, Cmd::Do(Act::CalidadProfile(i)))
                });
            }
            v
        };
        let quality_item = if p.settings.experimental {
            group("Calidad experimental", exp_items)
        } else {
            group("Mejoras", boosts)
        };
        let items = vec![
            item("Abrir…", "Ctrl+O", true, Cmd::Open),
            item("Abrir URL…", "Ctrl+U", true, Cmd::Url),
            line(),
            item(
                if on && !p.paused {
                    "Pausa"
                } else {
                    "Reproducir"
                },
                "Espacio",
                on || !p.items.is_empty(),
                Cmd::Toggle,
            ),
            item("Detener", "S", on, Cmd::Stop),
            item(
                "Anterior",
                "Re Pág",
                p.index.is_some_and(|i| i > 0),
                Cmd::Prev,
            ),
            item("Siguiente", "Av Pág", p.has_next(), Cmd::Next),
            group(
                "Capítulo",
                chapters
                    .iter()
                    .enumerate()
                    .map(|(i, c)| item(c, "", true, Cmd::Chapter(i)))
                    .collect(),
            ),
            line(),
            group("Pista de audio", of("audio")),
            group("Subtítulos", subs),
            group("Pista de vídeo", of("video")),
            quality_item,
            line(),
            item("Información", "I", on, Cmd::Info),
            Item {
                checked: FULL.get(),
                ..item("Pantalla completa", "Entrar", true, Cmd::Full)
            },
            item("Rotar", "R", on, Cmd::Rotate),
            Item {
                checked: p.looping,
                ..item("Repetir", "", true, Cmd::Do(Act::Loop))
            },
            item("Capturar fotograma", "C", on, Cmd::Do(Act::Shot)),
            item("Configuración", "Ctrl+S", true, Cmd::Config),
            line(),
            item("Salir", "Alt+F4", true, Cmd::Exit),
        ];
        let (x, y) = at.unwrap_or((40.0, 40.0));
        let k = self.over.scale;
        self.popup(
            items,
            self.placed.left + (x * k) as i32,
            self.placed.top + (y * k) as i32,
            216.0,
            false,
        );
    }

    pub(crate) fn popup(&mut self, items: Vec<Item>, x: i32, y: i32, width: f32, combo: bool) {
        let owner = self.config.as_ref().map_or(self.over.h, |c| c.w.h);
        let k = self.over.scale;
        let width = if combo {
            width
        } else {
            items
                .iter()
                .map(|i| {
                    self.gfx.text_width(&i.label, 12.5, false)
                        + self.gfx.text_width(i.key, 11.5, false)
                        + 70.0
                })
                .fold(width, f32::max)
                .min(520.0)
        };
        let height = Popup::total(&items).min(if combo { 266.0 } else { 640.0 });
        let work = win::monitor(self.main.h).1;
        let (pw, ph) = ((width * k) as i32, (height * k) as i32);
        let (x, y) = (
            x.min(work.right - pw).max(work.left),
            y.min(work.bottom - ph).max(work.top),
        );
        let Ok(h) = create(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            WS_POPUP,
            CLASS,
            "Menú",
            RECT {
                left: x,
                top: y,
                right: x + pw,
                bottom: y + ph,
            },
            owner,
        ) else {
            return;
        };
        let mut w = self.glazed(h, 18.0);
        w.scale = k;
        self.popups.push(Popup {
            w,
            items,
            sel: None,
            scroll: 0.0,
        });
        self.redraw();
        unsafe {
            let _ = SetWindowPos(
                h,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn close_popups(&mut self, keep: usize) {
        while self.popups.len() > keep {
            let p = self.popups.pop().unwrap();
            let h = p.w.h;
            drop(p);
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }

    fn open_sub(&mut self, n: usize, i: usize) {
        self.close_popups(n + 1);
        let p = &self.popups[n];
        let (a, wr) = (p.row(i), win::window_rect(p.w.h));
        let sub = p.items[i].sub.clone();
        if !sub.is_empty() {
            self.popup(
                sub,
                wr.right + 2,
                wr.top + ((a.y - POP) * p.w.scale) as i32,
                150.0,
                false,
            )
        }
    }

    fn choose(&mut self, n: usize, i: usize) {
        let it = self.popups[n].items[i].clone();
        if !it.on {
            return;
        }
        if !it.sub.is_empty() {
            return self.open_sub(n, i);
        }
        self.close_popups(0);
        self.run(it.cmd);
    }

    fn popup_mouse(&mut self, n: usize, m: Mouse, py: i32) {
        let p = &mut self.popups[n];
        let at = p.find(py as f32 / p.w.scale);
        match m {
            Mouse::Move if at != p.sel => {
                p.sel = at;
                p.w.dirty = true;
                match at {
                    Some(i) => self.open_sub(n, i),
                    None => self.close_popups(n + 1),
                }
            }
            Mouse::Up => {
                if let Some(i) = at {
                    self.choose(n, i)
                }
            }
            _ => {}
        }
    }

    fn popup_key(&mut self, k: VIRTUAL_KEY) {
        let n = self.popups.len() - 1;
        let p = &mut self.popups[n];
        let len = p.items.len();
        match k {
            VK_DOWN | VK_UP => {
                let d = if k == VK_DOWN { 1 } else { len - 1 };
                let mut i = p.sel.unwrap_or(if k == VK_DOWN { len - 1 } else { 0 });
                for _ in 0..len {
                    i = (i + d) % len;
                    if p.items[i].on {
                        break;
                    }
                }
                p.sel = Some(i);
                let (a, h) = (p.row(i), p.w.size().1);
                if a.y < 0.0 {
                    p.scroll += a.y
                } else if a.y + a.h > h {
                    p.scroll += a.y + a.h - h
                }
                p.w.dirty = true;
            }
            VK_RETURN | VK_SPACE | VK_RIGHT => {
                if let Some(i) = p.sel {
                    if k != VK_RIGHT || !p.items[i].sub.is_empty() {
                        self.choose(n, i)
                    }
                }
            }
            VK_LEFT if n > 0 => self.close_popups(n),
            VK_ESCAPE => self.close_popups(n),
            _ => {}
        }
    }
}
