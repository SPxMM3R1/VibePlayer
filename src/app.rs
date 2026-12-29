//! Ventanas e interfaz de VibePlayer.
//!
//! Los mensajes de Windows se convierten en eventos y pasan por una cola: así el estado nunca se toca
//! dos veces a la vez, aunque Windows llame a la ventana mientras se está atendiendo otro evento.
use crate::{assoc, gfx::*, glass::{Glass, Pane}, mpv::{Mpv, Msg}, player::{self, Notice, Player}, settings::{self, Settings}, update::{self, Status}, win::{self, Ask, Backdrop}};
use std::{cell::{Cell, RefCell}, collections::{HashMap, VecDeque}, sync::Mutex};
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::{DataExchange::COPYDATASTRUCT, Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED}, LibraryLoader::GetModuleHandleW, Threading::*};
use windows::Win32::UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*};

/// Separación entre las piezas flotantes y el borde de la ventana.
const EDGE: f32 = 20.0;
const PANEL: f32 = 104.0;
/// Alto que ocupan los controles al pie de la ventana.
const BELOW: f32 = PANEL + EDGE;
const LIST_HEAD: f32 = 52.0;
const LIST_ROW: f32 = 40.0;
/// Margen interior de los menús.
const POP: f32 = 7.0;
const ACCENT: u32 = 0xFFF5386A;
const ROSE: u32 = 0xFFFF7A9C;
const INK: u32 = 0xFFF5F4F7;
const SOFT: u32 = 0xFFC3BFCB;
const LINE: u32 = 0x26FFFFFF;
const GLASS: u32 = 0xB3211D28;

const TABS: [(&str, char); 5] = [("General", '\u{E713}'), ("Vídeo", '\u{E714}'), ("Audio", '\u{E767}'), ("Subtítulos", '\u{E7F0}'), ("Archivos", '\u{E8B7}')];

// ---------------------------------------------------------------- eventos

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mouse { Move, Down, Up, Double, Right }

pub enum Ev {
    Key(isize, u16), Mouse(isize, Mouse, i32, i32), Wheel(isize, f32), Leave(isize), Timer(usize), Layout, Resized(isize), Paint(isize),
    Drop(isize, Vec<String>), Engine(std::result::Result<Mpv, String>), Mpv(Msg), Asked(Ask, Vec<String>), Close(isize), Inactive, Scale(isize, f32), Update(Status), Sized, Focus(isize), Launched(Vec<String>), Length(String, f64),
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static LATER: RefCell<Vec<(HWND, Ask)>> = const { RefCell::new(Vec::new()) };
    // Datos que hay que contestar a Windows en el acto, sin pasar por la cola.
    static MAIN: Cell<isize> = const { Cell::new(0) };
    static OVERLAY: Cell<isize> = const { Cell::new(0) };
    static CONFIG: Cell<isize> = const { Cell::new(0) };
    static FULL: Cell<bool> = const { Cell::new(false) };
    static CURSOR: Cell<Option<PCWSTR>> = const { Cell::new(Some(IDC_ARROW)) };
    static READY: Cell<bool> = const { Cell::new(false) };
    /// Zonas activas de la barra; fuera de ellas los clics atraviesan la ventana cuando no hay vídeo.
    static OVER_HITS: RefCell<Vec<R>> = const { RefCell::new(Vec::new()) };
}
static FROM_ENGINE: Mutex<VecDeque<Ev>> = Mutex::new(VecDeque::new());
const WM_ENGINE: u32 = WM_APP + 1;

fn id(h: HWND) -> isize { h.0 as isize }
fn hwnd(i: isize) -> HWND { HWND(i as _) }

/// Pone o quita una ventana de la barra de tareas. Windows exige ocultarla y mostrarla para que lo note.
fn taskbar(h: HWND, on: bool) {
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let want = if on { (style & !WS_EX_TOOLWINDOW.0) | WS_EX_APPWINDOW.0 } else { (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0 };
        if want == style { return }
        let visible = IsWindowVisible(h).as_bool();
        if visible { let _ = ShowWindow(h, SW_HIDE); }
        SetWindowLongPtrW(h, GWL_EXSTYLE, want as isize);
        if visible { let _ = ShowWindow(h, SW_SHOWNOACTIVATE); }
    }
}

pub fn send(ev: Ev) {
    QUEUE.with(|q| q.borrow_mut().push_back(ev));
    loop {
        let busy = APP.with(|a| {
            let Ok(mut a) = a.try_borrow_mut() else { return true };
            let Some(app) = a.as_mut() else { QUEUE.with(|q| q.borrow_mut().clear()); return true };
            while let Some(ev) = QUEUE.with(|q| q.borrow_mut().pop_front()) { app.handle(ev) }
            app.redraw();
            false
        });
        if busy { return }
        // Los diálogos tienen su propio bucle de mensajes: se abren con el estado libre.
        for (owner, what) in LATER.take() {
            let files = win::ask(owner, what);
            QUEUE.with(|q| q.borrow_mut().push_back(Ev::Asked(what, files)));
        }
        if QUEUE.with(|q| q.borrow().is_empty()) { return }
    }
}

/// Acceso al estado desde fuera; se usa en las pruebas.
pub fn with<T>(f: impl FnOnce(&mut App) -> T) -> T { let t = APP.with(|a| f(a.borrow_mut().as_mut().expect("app"))); send(Ev::Layout); t }

fn xy(l: LPARAM) -> (i32, i32) { ((l.0 & 0xFFFF) as i16 as i32, ((l.0 >> 16) & 0xFFFF) as i16 as i32) }

const MIN_WIDTH: f32 = 680.0;
/// Alto 16:9 para un ancho dado.
fn height_for(w: i32) -> i32 { (w as f32 * 9.0 / 16.0).round() as i32 }
/// El mayor ancho con proporción 16:9 que cabe en ese espacio.
fn fit_width(w: i32, h: i32, k: f32) -> i32 {
    if (height_for(w) - h).abs() <= 1 { return w }
    w.min((h as f32 * 16.0 / 9.0).round() as i32).max((MIN_WIDTH * k) as i32)
}
/// Ajusta el rectángulo mientras se arrastra un borde; el lado opuesto no se mueve.
fn keep_ratio(a: &mut RECT, edge: u32, k: f32, work: RECT) {
    let (left, top) = (matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT), matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT));
    let (w, h) = (a.right - a.left, a.bottom - a.top);
    let from_height = (h as f32 * 16.0 / 9.0).round() as i32;
    let w = match edge { WMSZ_LEFT | WMSZ_RIGHT => w, WMSZ_TOP | WMSZ_BOTTOM => from_height, _ => w.max(from_height) };
    let w = w.min(fit_width(work.right - work.left, work.bottom - work.top, k)).max((MIN_WIDTH * k) as i32);
    let h = height_for(w);
    if left { a.left = a.right - w } else { a.right = a.left + w }
    if top { a.top = a.bottom - h } else { a.bottom = a.top + h }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let me = id(h);
    let def = || DefWindowProcW(h, msg, wp, lp);
    let (main, over, config) = (MAIN.get() == me, OVERLAY.get() == me, CONFIG.get() == me);
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 => {
            if main && IsZoomed(h).as_bool() && !FULL.get() { *(lp.0 as *mut RECT) = win::monitor(h).1 }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let k = GetDpiForWindow(h) as f32 / 96.0;
            let (r, (sx, sy)) = (win::window_rect(h), xy(lp));
            let (x, y, ww, hh) = ((sx - r.left) as f32 / k, (sy - r.top) as f32 / k, (r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k);
            if main && !IsZoomed(h).as_bool() && !FULL.get() {
                const M: f32 = 6.0;
                let (l, rr, t, b) = (x < M, x >= ww - M, y < M, y >= hh - M);
                let hit = match (l, rr, t, b) { (true, _, true, _) => HTTOPLEFT, (_, true, true, _) => HTTOPRIGHT, (true, _, _, true) => HTBOTTOMLEFT, (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT, (_, true, ..) => HTRIGHT, (_, _, true, _) => HTTOP, (.., true) => HTBOTTOM, _ => HTCLIENT };
                if hit != HTCLIENT { return LRESULT(hit as _) }
            }
            if over && !IsWindowVisible(hwnd(MAIN.get())).as_bool() && !OVER_HITS.with(|h| h.borrow().iter().any(|a| a.has(x, y))) { return LRESULT(HTTRANSPARENT as _) }
            return LRESULT(if config && y < 56.0 && x < ww - 64.0 { HTCAPTION } else { HTCLIENT } as _);
        }
        WM_GETMINMAXINFO if main => {
            let k = GetDpiForWindow(h) as f32 / 96.0;
            let m = &mut *(lp.0 as *mut MINMAXINFO);
            let w = (MIN_WIDTH * k) as i32;
            m.ptMinTrackSize = POINT { x: w, y: height_for(w) };
            return LRESULT(0);
        }
        WM_SIZING if main => {
            keep_ratio(&mut *(lp.0 as *mut RECT), wp.0 as u32, GetDpiForWindow(h) as f32 / 96.0, win::monitor(h).1);
            return LRESULT(1);
        }
        // Cubre lo que no pasa por arrastrar un borde, como acoplar la ventana a un lado de la pantalla.
        WM_WINDOWPOSCHANGING if main => {
            let r = def();
            let p = &mut *(lp.0 as *mut WINDOWPOS);
            if p.flags.0 & SWP_NOSIZE.0 == 0 && !FULL.get() && !IsZoomed(h).as_bool() && !IsIconic(h).as_bool() {
                let k = GetDpiForWindow(h) as f32 / 96.0;
                p.cx = fit_width(p.cx, p.cy, k);
                p.cy = height_for(p.cx);
            }
            return r;
        }
        // Mantiene encendido Mica aunque la ventana no tenga el foco.
        WM_NCACTIVATE => return DefWindowProcW(h, msg, WPARAM(1), LPARAM(-1)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => { let _ = ValidateRect(h, None); send(Ev::Paint(me)); return LRESULT(0) }
        WM_SETCURSOR if over && (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            SetCursor(CURSOR.get().map(|c| LoadCursorW(None, c).unwrap_or_default()).unwrap_or_default());
            return LRESULT(1);
        }
        // Con vídeo el teclado se queda en la ventana principal; sin él, la barra es la única ventana activable.
        WM_MOUSEACTIVATE if !(main || config) && !(over && !IsWindowVisible(hwnd(MAIN.get())).as_bool()) => return LRESULT(MA_NOACTIVATE as _),
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => { send(Ev::Inactive); return def() }
        WM_NCLBUTTONDOWN => { send(Ev::Inactive); return def() }
        WM_KEYDOWN => { send(Ev::Key(me, wp.0 as u16)); return LRESULT(0) }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP => {
            let (x, y) = xy(lp);
            if msg == WM_MOUSEMOVE { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }); }
            send(Ev::Mouse(me, match msg { WM_MOUSEMOVE => Mouse::Move, WM_LBUTTONDOWN => Mouse::Down, WM_LBUTTONUP => Mouse::Up, WM_LBUTTONDBLCLK => Mouse::Double, _ => Mouse::Right }, x, y));
            return LRESULT(0);
        }
        WM_NCMOUSEMOVE | WM_MOUSELEAVE => { send(Ev::Leave(me)); return def() }
        WM_MOUSEWHEEL => { send(Ev::Wheel(me, ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0)); return LRESULT(0) }
        WM_EXITSIZEMOVE if main => { send(Ev::Sized); return LRESULT(0) }
        WM_SETFOCUS if config => { send(Ev::Focus(me)); return LRESULT(0) }
        WM_TIMER => { send(Ev::Timer(wp.0)); return LRESULT(0) }
        WM_WINDOWPOSCHANGED => { let r = def(); send(if main { Ev::Layout } else { Ev::Resized(me) }); return r }
        WM_DPICHANGED => {
            let r = *(lp.0 as *const RECT);
            send(Ev::Scale(me, (wp.0 & 0xFFFF) as f32 / 96.0));
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_DROPFILES => { send(Ev::Drop(me, win::dropped(HDROP(wp.0 as _)))); return LRESULT(0) }
        // Otro VibePlayer recién abierto entrega sus archivos a esta ventana.
        WM_COPYDATA if main => {
            let d = &*(lp.0 as *const COPYDATASTRUCT);
            if d.dwData != LAUNCH || d.cbData > 1 << 20 { return LRESULT(0) }
            if !READY.get() { return LRESULT(0) }
            let bytes = if d.cbData == 0 { &[][..] } else { std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize) };
            let Ok(files) = serde_json::from_slice(bytes) else { return LRESULT(0) };
            send(Ev::Launched(files));
            return LRESULT(1);
        }
        WM_CLOSE => { send(Ev::Close(me)); return LRESULT(0) }
        WM_ENGINE => {
            loop { let Some(ev) = FROM_ENGINE.lock().unwrap().pop_front() else { break }; send(ev) }
            return LRESULT(0);
        }
        _ => {}
    }
    def()
}

// ---------------------------------------------------------------- ventanas

/// Lo que hace una zona sensible al ratón.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Nothing, Name, Min, Max, Close, Update,
    Play, Stop, Prev, Next, Frame, List, Boosts, Loop, Sound, Info, Shot, Subs, Mute, Seek, Volume, Boost(usize),
    ListAdd, ListClose, ListRow(usize),
    Tab(usize), Row(usize, usize), Slide(usize, usize), Zero(usize, usize), Ext(usize), AllExt, Associate, Accept, Cancel,
}
impl Act {
    /// Zonas del panel que no son un botón: sirven para mover la ventana.
    fn still(self) -> bool { matches!(self, Act::Nothing | Act::Name) }
    fn slider(self) -> bool { matches!(self, Act::Seek | Act::Volume | Act::Slide(..)) }
}

/// `pane` es el vidrio de la ventana, si lo tiene, y `radius` el de sus esquinas.
pub struct Win { pub h: HWND, surf: Option<Surface>, pane: Option<Pane>, radius: f32, above: bool, pub hits: Vec<(R, Act)>, hover: Option<Act>, pressed: Option<Act>, scale: f32, dirty: bool, mouse: (f32, f32) }
impl Win {
    fn new(h: HWND) -> Win { Win { h, surf: None, pane: None, radius: 0.0, above: true, hits: vec![], hover: None, pressed: None, scale: unsafe { GetDpiForWindow(h) } as f32 / 96.0, dirty: true, mouse: (0.0, 0.0) } }
    fn size(&self) -> (f32, f32) { let (a, b) = win::client(self.h); (a as f32 / self.scale, b as f32 / self.scale) }
    fn at(&self, x: f32, y: f32) -> Option<(R, Act)> { self.hits.iter().rev().find(|(r, _)| r.has(x, y)).copied() }
    fn paint(&mut self, g: &Gfx, f: impl FnOnce(&Gfx, f32, f32, Option<Act>) -> Vec<(R, Act)>) -> bool {
        self.dirty = false;
        let (pw, ph) = win::client(self.h);
        if pw <= 0 || ph <= 0 { return true }
        let size = (pw as u32, ph as u32);
        if self.surf.is_none() { self.surf = g.surface(self.h, size, self.above).ok(); }
        if let Some(p) = &self.pane { p.shape(pw as f32, ph as f32, self.radius * self.scale) }
        let Some(s) = self.surf.as_mut() else { return false };
        let (scale, hover) = (self.scale, self.hover);
        let mut hits = vec![];
        let ok = g.draw(s, size, scale, |g| hits = f(g, pw as f32 / scale, ph as f32 / scale, hover)).is_ok();
        self.hits = hits;
        ok
    }
}

#[derive(Clone)]
pub enum Cmd { None, Open, Toggle, Stop, Prev, Next, Chapter(usize), Track(String, String), LoadSub, Info, Full, Rotate, Config, Exit, Do(Act), Pick(usize, usize, String) }
#[derive(Clone)]
pub struct Item { pub label: String, key: &'static str, pub on: bool, checked: bool, line: bool, cmd: Cmd, pub sub: Vec<Item> }
fn item(label: &str, key: &'static str, on: bool, cmd: Cmd) -> Item { Item { label: label.into(), key, on, checked: false, line: false, cmd, sub: vec![] } }
fn line() -> Item { Item { line: true, on: false, ..item("", "", false, Cmd::None) } }
fn group(label: &str, sub: Vec<Item>) -> Item { Item { sub: sub.clone(), ..item(label, "", !sub.is_empty(), Cmd::None) } }

pub struct Popup { pub w: Win, pub items: Vec<Item>, sel: Option<usize>, scroll: f32 }
impl Popup {
    fn height(i: &Item) -> f32 { if i.line { 9.0 } else { 28.0 } }
    fn total(items: &[Item]) -> f32 { items.iter().map(Self::height).sum::<f32>() + 2.0 * POP }
    fn row(&self, n: usize) -> R { popup_rows(self, self.w.size().0)[n] }
    fn find(&self, y: f32) -> Option<usize> { (0..self.items.len()).find(|n| { let a = self.row(*n); y >= a.y && y < a.y + a.h }).filter(|n| self.items[*n].on) }
}

// ---------------------------------------------------------------- configuración

type Get<T> = fn(&mut Settings) -> &mut T;
enum Row { Head(&'static str), Check(&'static str, Get<bool>), Pick(&'static str, Vec<&'static str>, Get<String>), Delay(Get<i32>), Folder, Update, Types, Associate, Note(&'static str) }

fn page(tab: usize) -> [Vec<Row>; 2] {
    use Row::*;
    match tab {
        0 => [vec![Head("Apariencia"), Pick("Fuente de la aplicación", settings::FONTS.to_vec(), |s| &mut s.ui_font), Head("Configuración general"),
                Check("Siempre visible", |s| &mut s.on_top), Check("Iniciar la aplicación en pantalla completa", |s| &mut s.app_fullscreen), Head("Capturar fotograma"), Folder],
            vec![Head("Reproducir"), Check("Pasar solo al siguiente video", |s| &mut s.auto_next), Check("Reanudar donde quedó", |s| &mut s.resume),
                Check("Iniciar la reproducción en pantalla completa", |s| &mut s.play_fullscreen), Check("Búsqueda exacta (más lenta)", |s| &mut s.exact_seek),
                Pick("Paso para adelantar", vec!["5 s", "10 s", "30 s"], |s| &mut s.step),
                Head("Actualizaciones"), Check("Actualizar al cerrar la aplicación", |s| &mut s.auto_update), Update]],
        1 => [vec![Head("Aceleración de hardware"), Pick("Decodificador", player::DECODERS.iter().map(|d| d.0).collect(), |s| &mut s.decoder), Head("Desentrelazar"), Pick("Modo", vec!["Auto", "Desactivar"], |s| &mut s.deinterlace)],
            vec![Head("Proyección"), Pick("Formato de imagen", vec!["Original", "16:9", "4:3", "2.35:1"], |s| &mut s.aspect), Head("HDR"), Check("Llevar videos normales a HDR", |s| &mut s.auto_hdr)]],
        2 => [vec![Head("Configuración general"), Pick("Altavoces", vec!["Automático", "Estéreo", "5.1", "7.1"], |s| &mut s.channels), Check("Enviar audio original por HDMI o S/PDIF", |s| &mut s.bitstream)],
            vec![Head("Sincronización de labios"), Delay(|s| &mut s.audio_delay)]],
        4 => [vec![Head("Videos que abrirá VibePlayer"), Types],
            vec![Head("Aplicación predeterminada"), Note("Windows pide que lo confirmes tú: el botón registra los"), Note("formatos marcados y abre su página. Allí pulsa «Establecer"),
                Note("predeterminado» o elige VibePlayer en cada formato."), Associate]],
        _ => {
            let mut fonts = vec!["Agency FB"];
            fonts.extend(settings::FONTS.iter().filter(|f| !f.contains("WinUI")));
            fonts.extend(["Segoe UI", "Bahnschrift", "Arial", "Verdana"]);
            [vec![Head("Opciones de subtítulos"), Pick("Fuente", fonts, |s| &mut s.sub_font), Pick("Tamaño de fuente", vec!["Pequeño", "Normal", "Grande"], |s| &mut s.sub_size),
                Pick("Color de fuente", vec!["Amarillo", "Blanco", "Celeste"], |s| &mut s.sub_color), Pick("Codificación", vec!["Automática", "UTF-8", "Europa occidental"], |s| &mut s.sub_codepage),
                Check("Cargar subtítulos del mismo nombre", |s| &mut s.sub_auto)],
            vec![Head("Sincronización de los subtítulos"), Delay(|s| &mut s.sub_delay)]]
        }
    }
}
const BOOSTS: [(&str, Get<bool>); 5] = [("Movimiento más fluido", |s| &mut s.smooth), ("Realce de detalle", |s| &mut s.detail), ("Realce de luz", |s| &mut s.light), ("HDR automático", |s| &mut s.auto_hdr), ("Refuerzo de audio", |s| &mut s.audio_boost)];

pub struct Config { pub w: Win, pub tab: usize, old: Settings, focus: Option<Act> }
pub struct List { pub w: Win, scroll: f32, sel: Option<usize>, at: Option<RECT> }

#[derive(Clone, Copy, PartialEq)]
enum Open { None, Boosts, Sound }

const T_HIDE: usize = 1;
const T_OSD: usize = 2;
const T_INFO: usize = 3;
const T_TIP: usize = 4;

pub struct App {
    gfx: Gfx,
    pub player: Player,
    pub main: Win,
    pub over: Win,
    stage: HWND,
    /// Vidrio de las piezas que dibuja la ventana de controles, con el radio de sus esquinas.
    glass: Vec<(HWND, R, Option<Pane>, f32)>,
    blur: Option<Glass>,
    pub list: Option<List>,
    pub config: Option<Config>,
    pub popups: Vec<Popup>,
    pub panel: bool,
    open: Open,
    pub info: Option<Vec<String>>,
    pub osd: Option<Notice>,
    tip: Option<(Act, R)>,
    tip_on: bool,
    down: Option<(f32, f32)>,
    before: WINDOWPLACEMENT,
    /// La ventana principal solo se muestra con vídeo cargado.
    main_shown: bool,
    shown_once: bool,
    /// Si estaba maximizada al ocultarse, para restaurarla igual y conservar el tamaño fijado.
    zoomed: bool,
    opts: Options,
    placed: RECT,
    pub update: Status,
    restart: bool,
    /// Cuándo llegaron los últimos archivos desde fuera.
    launched: std::time::Instant,
    /// Formatos que hoy se abren con VibePlayer.
    defaults: Vec<bool>,
    /// Duración de los videos de la lista; vacía mientras se averigua.
    lengths: HashMap<String, Option<f64>>,
    /// Margen de los subtítulos aplicado ahora.
    lift: i32,
}

/// Cómo abrir la ventana. Las pruebas la abren sin tomar el foco.
#[derive(Clone, Copy)]
pub struct Options { pub activate: bool, pub at: Option<(i32, i32)> }

fn create(ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, class: PCWSTR, title: &str, a: RECT, owner: HWND) -> Result<HWND> {
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        CreateWindowExW(ex, class, &HSTRING::from(title), style, a.left, a.top, a.right - a.left, a.bottom - a.top, owner, None, inst, None)
    }
}
const CLASS: PCWSTR = w!("VibePlayer");
/// La ventana principal tiene su propia clase para que otro VibePlayer la encuentre.
const MAIN_CLASS: PCWSTR = w!("VibePlayer.Principal");
const LAUNCH: usize = 0x56425031;
const IN_USE: PCWSTR = w!("VibePlayer.EnUso");
const FRAME: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_THICKFRAME.0 | WS_CAPTION.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_CLIPCHILDREN.0);

/// Crea la ventana y arranca el motor.
pub fn start(files: Vec<String>, opts: Options) -> std::result::Result<(), String> {
    let e = |e: windows::core::Error| e.message();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let inst: HINSTANCE = GetModuleHandleW(None).map_err(e)?.into();
        for class in [CLASS, MAIN_CLASS] { RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, style: CS_DBLCLKS, lpfnWndProc: Some(wndproc), hInstance: inst,
            hIcon: win::app_icon(GetSystemMetrics(SM_CXICON)), hIconSm: win::app_icon(GetSystemMetrics(SM_CXSMICON)), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), lpszClassName: class, ..Default::default() }); }
        // El instalador espera a que se suelte este aviso; y la app, a que termine una instalación en curso.
        let _ = CreateMutexW(None, false, IN_USE);
        for _ in 0..150 {
            let Ok(m) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("VibePlayer.Instalando")) else { break };
            let _ = CloseHandle(m);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let mut settings = Settings::load();
        settings.volume = settings.volume.clamp(0.0, 100.0);
        let gfx = Gfx::new(&settings.ui_font).map_err(e)?;

        let k = GetDpiForSystem() as f32 / 96.0;
        let work = win::monitor(HWND::default()).1;
        let ww = ((settings.window_width.clamp(MIN_WIDTH, 16000.0) * k).round() as i32).min(fit_width(work.right - work.left, work.bottom - work.top, k));
        let hh = height_for(ww);
        let (x, y) = opts.at.unwrap_or((work.left + (work.right - work.left - ww) / 2, work.top + (work.bottom - work.top - hh) / 2));
        let a = RECT { left: x, top: y, right: x + ww, bottom: y + hh };
        let main = create(WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW, FRAME, MAIN_CLASS, "VibePlayer", a, HWND::default()).map_err(e)?;
        MAIN.set(id(main));
        win::decorate(main, Backdrop::Mica);
        let _ = SetWindowPos(main, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let stage = create(WINDOW_EX_STYLE(0), WS_CHILD | WS_CLIPCHILDREN | WINDOW_STYLE(4), w!("STATIC"), "", RECT { left: 0, top: 0, right: 10, bottom: 10 }, main).map_err(e)?;
        let blur = Glass::new().ok();
        let mut glass = vec![];
        for radius in [30.0, 22.0, 22.0, 22.0, 22.0] {
            let h = create(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "", RECT::default(), main).map_err(e)?;
            win::decorate(h, Backdrop::None);
            glass.push((h, R::default(), blur.as_ref().and_then(|b| b.pane(h).ok()), radius));
        }
        // La barra es la única ventana activable sin vídeo; con vídeo, WM_MOUSEACTIVATE le quita el foco.
        // Sin vídeo la barra ocupa la entrada de la barra de tareas; al reproducir se la cede a la ventana principal.
        let over = create(WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "VibePlayer", a, main).map_err(e)?;
        OVERLAY.set(id(over));
        win::decorate(over, Backdrop::None);
        DragAcceptFiles(over, true);
        DragAcceptFiles(main, true);

        let (volume, on_top, zoomed) = (settings.volume, settings.on_top, settings.maximized);
        let mut player = Player::new(settings);
        if !files.is_empty() { player.open(files) }
        let app = App { gfx, player, main: Win { above: false, ..Win::new(main) }, over: Win::new(over), stage, glass, blur, list: None, config: None, popups: vec![], panel: true, open: Open::None, info: None, osd: None,
            tip: None, tip_on: false, down: None, before: Default::default(), main_shown: false, shown_once: false, zoomed, opts, placed: Default::default(), update: Status::Idle, restart: false, launched: std::time::Instant::now(), defaults: vec![], lengths: HashMap::new(), lift: 0 };
        APP.with(|c| *c.borrow_mut() = Some(app));
        send(Ev::Layout);
        let _ = ShowWindow(over, SW_SHOWNOACTIVATE);
        if on_top { with(|a| a.top(true)) }
        send(Ev::Layout);
        READY.set(true);

        // libmpv pesa unos 100 MB: se carga en otro hilo para que la ventana aparezca enseguida.
        let (target, wid) = (id(main), id(stage));
        let post = move |ev: Ev| { FROM_ENGINE.lock().unwrap().push_back(ev); let _ = PostMessageW(hwnd(target), WM_ENGINE, WPARAM(0), LPARAM(0)); };
        std::thread::spawn(move || post(Ev::Engine(player::start_engine(wid, volume, move |m| post(Ev::Mpv(m))))));
        with(|a| if a.player.settings.auto_update { a.check_update(false) });
    }
    Ok(())
}

/// Si ya hay un VibePlayer abierto, le entrega los archivos y devuelve `true`.
fn hand_over(files: &[String]) -> bool {
    // La otra ventana puede tener otra carpeta de trabajo: las rutas van completas.
    let full: Vec<String> = files.iter().map(|f| if f.contains("://") { f.clone() } else { std::path::absolute(f).map_or(f.clone(), |p| p.to_string_lossy().into_owned()) }).collect();
    let json = serde_json::to_vec(&full).unwrap_or_default();
    unsafe {
        for _ in 0..100 {
            // La ventana puede estar oculta (solo la barra): se le entregan igualmente los archivos.
            if let Some(h) = FindWindowW(MAIN_CLASS, None).ok() {
                let (mut pid, mut answer) = (0, 0);
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let d = COPYDATASTRUCT { dwData: LAUNCH, cbData: json.len() as u32, lpData: json.as_ptr() as _ };
                let _ = SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as _), SMTO_ABORTIFHUNG, 5000, Some(&mut answer));
                if answer == 1 { return true }
            }
            // Quien crea el aviso es el primero y sigue adelante; se conserva hasta que termina el proceso.
            let Ok(m) = CreateMutexW(None, false, IN_USE) else { return false };
            if GetLastError() != ERROR_ALREADY_EXISTS { return false }
            let _ = CloseHandle(m);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    false
}

pub fn run(files: Vec<String>) -> std::result::Result<(), String> {
    if hand_over(&files) { return Ok(()) }
    start(files, Options { activate: true, at: None })?;
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
    }
    APP.take();
    Ok(())
}
/// Atiende mensajes durante un tiempo; se usa en las pruebas.
pub fn pump(ms: u64) {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    unsafe {
        let mut m = MSG::default();
        while std::time::Instant::now() < end {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }
}

pub fn clock(s: f64) -> String { let t = s.max(0.0) as u64; format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) }

/// Zonas del panel inferior para un ancho y alto dados.
struct Areas { panel: R, seek: R, boosts: R, sound: R, info: R, osd: R, small: bool }

impl App {
    fn areas(&self, w: f32, h: f32) -> Areas {
        let info = self.info.as_ref().map_or(0.0, |l| l.iter().map(|t| self.gfx.text_width(t, 13.0, false)).fold(120.0, f32::max) + 36.0);
        let osd = match &self.osd { Some(Notice::Text(t)) => (self.gfx.text_width(t, 16.0, false) + 40.0).max(132.0), _ => 132.0 };
        let time = self.gfx.text_width("0:00:00", 12.5, false) + 14.0;
        let (pw, y, small) = (w - 2.0 * EDGE, h - BELOW, w < 940.0);
        let bx = if small { EDGE } else { w / 2.0 - 34.0 - 120.0 + 20.0 - 145.0 };
        let osd_y = if self.player.loaded { EDGE } else { (y - 80.0).max(6.0) };
        Areas { panel: r(EDGE, y, pw, PANEL), seek: r(EDGE + 22.0 + time, y + 11.0, pw - 44.0 - 2.0 * time, 30.0), boosts: r(bx, (y - 12.0 - 248.0).max(6.0), 290.0, 248.0),
            sound: r(w - EDGE - 220.0, y - 60.0, 220.0, 48.0), info: r(w - EDGE - info, EDGE, info, 168.0), osd: r(EDGE, osd_y, osd, 64.0), small }
    }

    fn busy(&self) -> bool { !self.player.loaded || self.over.pressed.is_some_and(Act::slider) || self.open != Open::None || !self.popups.is_empty() }

    // ------------------------------------------------------------ eventos
    fn handle(&mut self, ev: Ev) {
        match ev {
            Ev::Engine(Ok(m)) => { self.player.ready(m); self.sync() }
            Ev::Engine(Err(e)) => { win::error(&format!("VibePlayer no pudo iniciar el motor de video.\n\n{e}")); self.quit() }
            Ev::Mpv(m) => {
                if self.player.on(m) { if self.panel || self.osd.is_some() { self.over.dirty = true } self.sync() }
                if std::mem::take(&mut self.player.opened) { self.show_panel(); if self.player.settings.play_fullscreen && !FULL.get() { self.fullscreen() } }
            }
            Ev::Timer(t) => self.timer(t),
            Ev::Layout => self.layout(),
            Ev::Length(f, t) => { self.lengths.insert(f, Some(t)); if let Some(l) = &mut self.list { l.w.dirty = true } }
            Ev::Paint(h) => { if let Some(w) = self.win(h) { w.dirty = true } }
            Ev::Resized(h) => { if let Some(w) = self.win(h) { w.dirty = true } }
            Ev::Scale(h, k) => { if let Some(w) = self.win(h) { w.scale = k; w.dirty = true } if h == id(self.main.h) { self.over.scale = k; self.over.dirty = true } }
            Ev::Drop(h, f) => { if self.config.is_none() { if self.list.as_ref().is_some_and(|l| id(l.w.h) == h) { self.player.add(f) } else { self.player.open(f) } self.sync() } }
            Ev::Asked(what, f) => if let Some(first) = f.first().cloned() {
                match what { Ask::Open => self.player.open(f), Ask::Add => self.player.add(f), Ask::Subtitle => self.player.add_subtitle(&first),
                    Ask::Folder => self.edit(|s| s.capture_folder = first) }
                self.sync()
            },
            Ev::Inactive => self.close_popups(0),
            // Se guarda al soltar el borde, sin esperar al cierre. Con la configuración abierta aún hay cambios sin aceptar.
            Ev::Sized => { self.keep_size(); if self.config.is_none() { self.player.settings.save() } }
            Ev::Launched(files) => {
                // Al abrir varios archivos a la vez, Windows inicia un programa por cada uno: el primero se reproduce y el resto va a la lista.
                let burst = self.launched.elapsed().as_millis() < 1000 && self.player.index.is_some();
                self.launched = std::time::Instant::now();
                if burst { let new = files.into_iter().filter(|f| !self.player.items.iter().any(|i| i.eq_ignore_ascii_case(f))).collect(); self.player.add(new); if let Some(l) = &mut self.list { l.w.dirty = true } }
                else if !files.is_empty() { self.player.open(files) }
                unsafe {
                    if IsIconic(self.main.h).as_bool() { let _ = ShowWindow(self.main.h, SW_RESTORE); }
                    if self.opts.activate { let _ = SetForegroundWindow(self.focus_window()); }
                }
                self.sync();
            }
            Ev::Focus(_) => self.refresh_defaults(),
            Ev::Update(s) => { self.update = s; self.over.dirty = true; if let Some(c) = &mut self.config { c.w.dirty = true } }
            Ev::Close(h) => {
                if self.config.as_ref().is_some_and(|c| id(c.w.h) == h) { self.close_config(false) }
                else if self.list.as_ref().is_some_and(|l| id(l.w.h) == h) { self.toggle_list() }
                else { self.quit() }
            }
            Ev::Leave(h) => {
                if let Some(w) = self.win(h) { if w.hover.take().is_some() { w.dirty = true } }
                if h == id(self.over.h) { self.tip = None; self.tip_on = false; if !self.busy() && !self.on_list() { self.hide_panel() } }
            }
            Ev::Wheel(_, d) => {
                if let Some(p) = self.popups.last_mut() {
                    let max = (Popup::total(&p.items) - p.w.size().1).max(0.0);
                    p.scroll = (p.scroll - d * 60.0).clamp(0.0, max); p.w.dirty = true;
                } else if self.config.is_some() {}
                else if let Some(l) = self.list.as_mut().filter(|l| under(l.w.h)) {
                    let max = (self.player.items.len() as f32 * LIST_ROW - (l.w.size().1 - LIST_HEAD - 10.0)).max(0.0);
                    l.scroll = (l.scroll - d * 72.0).clamp(0.0, max); l.w.dirty = true;
                } else { self.step_volume(d.signum() as f64 * 5.0) }
            }
            Ev::Key(h, k) => self.key(h, k),
            Ev::Mouse(h, m, x, y) => self.mouse(h, m, x, y),
        }
    }

    fn win(&mut self, h: isize) -> Option<&mut Win> {
        if id(self.main.h) == h { return Some(&mut self.main) }
        if id(self.over.h) == h { return Some(&mut self.over) }
        if let Some(c) = self.config.as_mut().filter(|c| id(c.w.h) == h) { return Some(&mut c.w) }
        if let Some(l) = self.list.as_mut().filter(|l| id(l.w.h) == h) { return Some(&mut l.w) }
        self.popups.iter_mut().map(|p| &mut p.w).find(|w| id(w.h) == h)
    }

    /// Pone al día todo lo que depende del reproductor.
    pub fn sync(&mut self) {
        let title = self.player.name();
        let text = title.map_or("VibePlayer".into(), |n| format!("{n} - VibePlayer"));
        unsafe {
            let mut b = [0u16; 600];
            let n = GetWindowTextW(self.main.h, &mut b) as usize;
            if String::from_utf16_lossy(&b[..n]) != text { let _ = SetWindowTextW(self.main.h, &HSTRING::from(text)); self.over.dirty = true; if let Some(l) = &mut self.list { l.w.dirty = true } }
            // Sin video se oculta la superficie negra para que se vea Mica.
            if IsWindowVisible(self.stage).as_bool() != self.player.loaded { let _ = ShowWindow(self.stage, if self.player.loaded { SW_SHOWNA } else { SW_HIDE }); self.over.dirty = true; self.main.dirty = true }
        }
        if self.player.loaded != self.main_shown { self.set_main(self.player.loaded) }
        if !self.player.loaded { self.panel = true; if self.info.take().is_some() { self.stop(T_INFO) } CURSOR.set(Some(IDC_ARROW)); }
        if let Some(l) = &mut self.list { if l.sel != self.player.index { l.sel = self.player.index; l.w.dirty = true } }
        if let Some(n) = self.player.notice.take() { self.osd = Some(n); self.after(T_OSD, 1200); self.over.dirty = true }
        self.over.dirty |= self.panel;
        self.find_lengths();
    }

    /// La ventana que debe tener el foco: la del vídeo si está abierta; si no, la barra.
    fn focus_window(&self) -> HWND { if self.player.loaded { self.main.h } else { self.over.h } }

    /// Muestra u oculta la ventana del vídeo sin cambiar su tamaño ni su posición.
    fn set_main(&mut self, show: bool) {
        if show == self.main_shown { return }
        let h = self.main.h;
        if show {
            taskbar(self.over.h, false);
            unsafe {
                if self.zoomed { let _ = ShowWindow(h, SW_SHOWMAXIMIZED); }
                else if self.opts.activate { let _ = ShowWindow(h, SW_SHOW); }
                else { let _ = ShowWindow(h, SW_SHOWNOACTIVATE); }
            }
            self.main_shown = true;
            let first = !self.shown_once;
            self.shown_once = true;
            self.layout();
            if first && self.player.settings.app_fullscreen && !FULL.get() { self.fullscreen(); }
            if self.opts.activate { unsafe { let _ = SetForegroundWindow(h); } }
        } else {
            unsafe { self.zoomed = IsZoomed(h).as_bool(); let _ = ShowWindow(h, SW_HIDE); }
            taskbar(self.over.h, true);
            self.main_shown = false;
            self.over.dirty = true;
            if self.opts.activate { unsafe { let _ = SetForegroundWindow(self.over.h); } }
        }
    }

    fn after(&self, t: usize, ms: u32) { unsafe { SetTimer(self.main.h, t, ms, None); } }
    fn stop(&self, t: usize) { unsafe { let _ = KillTimer(self.main.h, t); } }

    fn timer(&mut self, t: usize) {
        match t {
            T_HIDE => { let over_panel = self.over.hover.is_some() || self.on_list(); if !over_panel && !self.busy() { self.hide_panel() } }
            T_OSD => { self.stop(t); self.osd = None; self.over.dirty = true }
            T_INFO => if self.info.is_some() { self.info = Some(self.player.details()); self.over.dirty = true },
            T_TIP => { self.stop(t); self.tip_on = self.tip.is_some(); self.over.dirty = true }
            _ => {}
        }
    }

    fn on_list(&self) -> bool { self.panel && self.list.as_ref().is_some_and(|l| under(l.w.h)) }
    pub fn show_panel(&mut self) {
        if !self.panel { self.panel = true; self.over.dirty = true }
        if CURSOR.get().is_none() { CURSOR.set(Some(IDC_ARROW)) }
        self.after(T_HIDE, 2500);
    }
    fn hide_panel(&mut self) {
        if !self.player.loaded { return }
        self.stop(T_HIDE);
        self.panel = false; self.tip = None; self.tip_on = false; self.over.dirty = true;
        if FULL.get() && under(self.over.h) { CURSOR.set(None); unsafe { SetCursor(None); } }
    }

    fn layout(&mut self) {
        unsafe {
            if IsIconic(self.main.h).as_bool() { self.over.dirty = true; return }
            let (cw, ch) = win::client(self.main.h);
            let mut o = POINT::default();
            let _ = ClientToScreen(self.main.h, &mut o);
            let a = RECT { left: o.x, top: o.y, right: o.x + cw, bottom: o.y + ch.max(1) };
            if a == self.placed { return }
            let resized = (a.right - a.left, a.bottom - a.top) != (self.placed.right - self.placed.left, self.placed.bottom - self.placed.top);
            self.placed = a;
            if resized { let _ = SetWindowPos(self.stage, None, 0, 0, cw, ch.max(1), SWP_NOZORDER | SWP_NOACTIVATE); }
            let _ = SetWindowPos(self.over.h, None, a.left, a.top, cw, a.bottom - a.top, SWP_NOZORDER | SWP_NOACTIVATE);
            for g in &mut self.glass { g.1 = r(-1.0, 0.0, 0.0, 0.0) }
            self.main.dirty |= resized;
            if resized { self.over.dirty = true } else { self.place_glass() }
        }
    }

    /// Un vidrio detrás de cada panel, entre el video y los controles.
    fn place_glass(&mut self) {
        let (w, h) = self.over.size();
        let a = self.areas(w, h);
        let shown = unsafe { !IsIconic(self.main.h).as_bool() };
        let want = [(a.panel, self.panel), (a.boosts, self.open == Open::Boosts), (a.sound, self.open == Open::Sound), (a.info, self.info.is_some()), (a.osd, self.osd.is_some())];
        let k = self.over.scale;
        for (g, (at, on)) in self.glass.iter_mut().zip(want) {
            let at = if on && shown { at } else { R::default() };
            if g.1 == at { continue }
            g.1 = at;
            unsafe {
                let _ = if at == R::default() { SetWindowPos(g.0, None, 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) } else {
                    let (x, y) = ((at.x * k).round() as i32, (at.y * k).round() as i32);
                    SetWindowPos(g.0, self.over.h, self.placed.left + x, self.placed.top + y, ((at.x + at.w) * k).round() as i32 - x, ((at.y + at.h) * k).round() as i32 - y, SWP_SHOWWINDOW | SWP_NOACTIVATE)
                };
            }
            if let Some(p) = &g.2 { p.shape((at.w * k).round(), (at.h * k).round(), g.3 * k) }
        }
        // Con los controles a la vista, los subtítulos suben para no quedar detrás. libmpv mide en 720 líneas.
        let lift = if self.panel { (BELOW / h.max(1.0) * 720.0) as i32 + 10 } else { 14 };
        if self.player.mpv.is_some() && lift != self.lift { self.lift = lift; self.player.set("sub-margin-y", &lift.to_string()) }
        self.place_list(w, h);
    }

    /// La lista flota sobre los controles, a la derecha, y se oculta con ellos.
    fn place_list(&mut self, w: f32, h: f32) {
        let k = self.over.scale;
        let on = self.panel && unsafe { !IsIconic(self.main.h).as_bool() };
        let high = (LIST_HEAD + 10.0 + self.player.items.len() as f32 * LIST_ROW).clamp(142.0, 412.0).min(h - BELOW - 24.0);
        let Some(l) = &mut self.list else { return };
        let (x, y) = (self.placed.left + ((w - EDGE - 350.0) * k).round() as i32, self.placed.top + ((h - BELOW - 12.0 - high) * k).round() as i32);
        let at = on.then_some(RECT { left: x, top: y, right: x + (350.0 * k).round() as i32, bottom: y + (high * k).round() as i32 });
        if l.at == at { return }
        l.at = at;
        unsafe { let _ = match at {
            Some(a) => SetWindowPos(l.w.h, None, a.left, a.top, a.right - a.left, a.bottom - a.top, SWP_SHOWWINDOW | SWP_NOZORDER | SWP_NOACTIVATE),
            None => SetWindowPos(l.w.h, None, 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE),
        }; }
        l.w.dirty = true;
    }

    // ------------------------------------------------------------ órdenes
    pub fn act(&mut self, a: Act) {
        let p = &mut self.player;
        match a {
            Act::Play => if !p.loaded && p.items.is_empty() { self.ask(Ask::Open) } else { p.toggle() },
            Act::Stop => p.stop(), Act::Prev => p.previous(), Act::Next => p.next(), Act::Frame => p.frame(),
            Act::Loop => p.toggle_loop(), Act::Shot => p.capture(), Act::Subs => p.toggle_subs(), Act::Mute => p.toggle_mute(),
            Act::List => self.toggle_list(), Act::Info => self.toggle_info(),
            Act::Boosts => self.open = if self.open == Open::Boosts { Open::None } else { Open::Boosts },
            Act::Sound => self.open = if self.open == Open::Sound { Open::None } else { Open::Sound },
            Act::Boost(i) => { let v = BOOSTS[i].1(&mut p.settings); *v = !*v; p.apply(); p.settings.save();
                if BOOSTS[i].0.starts_with("HDR") && p.settings.auto_hdr && p.loaded && !p.hdr_output() { p.notice = Some(Notice::Text("Activa HDR en Windows para notarlo".into())) }
            }
            Act::Update => self.update_click(),
            Act::Min => if self.player.loaded { unsafe { let _ = ShowWindow(self.main.h, SW_MINIMIZE); } }, Act::Max => if self.player.loaded { self.maximize() }, Act::Close => self.quit(),
            Act::ListAdd => self.ask(Ask::Add), Act::ListClose => self.toggle_list(),
            Act::ListRow(i) => if let Some(l) = &mut self.list { l.sel = Some(i); l.w.dirty = true },
            Act::Tab(i) => if let Some(c) = &mut self.config { c.tab = i; c.w.dirty = true },
            Act::Row(c, i) => self.row(c, i),
            Act::Zero(c, i) => self.delay(c, i, 0),
            Act::Ext(i) => self.edit(|s| { let e = player::VIDEO[i]; if s.video_types.iter().any(|t| t == e) { s.video_types.retain(|t| t != e) } else { s.video_types.push(e.into()) } }),
            Act::AllExt => self.edit(|s| s.video_types = if s.video_types.len() < player::VIDEO.len() { player::VIDEO.iter().map(|e| e.to_string()).collect() } else { vec![] }),
            Act::Associate => {
                // Es una orden inmediata: «Cancelar» ya no la deshace, así que la selección se guarda.
                let types = self.player.settings.video_types.clone();
                if let Some(c) = &mut self.config { c.old.video_types = types.clone(); c.old.save() }
                if assoc::register(&types) { assoc::open_settings() } else { self.player.notice = Some(Notice::Text("No se pudieron registrar los formatos".into())) }
                self.refresh_defaults();
            }
            Act::Accept => self.close_config(true), Act::Cancel => self.close_config(false),
            Act::Nothing | Act::Name | Act::Seek | Act::Volume | Act::Slide(..) => {}
        }
        self.over.dirty = true;
        self.sync();
    }

    fn run(&mut self, c: Cmd) {
        match c {
            Cmd::None => {}
            Cmd::Open => self.ask(Ask::Open), Cmd::Toggle => self.player.toggle(), Cmd::Stop => self.player.stop(), Cmd::Prev => self.player.previous(), Cmd::Next => self.player.next(),
            Cmd::Chapter(i) => self.player.chapter(i), Cmd::Track(k, i) => self.player.select(&k, &i), Cmd::LoadSub => self.ask(Ask::Subtitle),
            Cmd::Info => self.toggle_info(), Cmd::Full => self.fullscreen(), Cmd::Rotate => self.player.rotate(), Cmd::Config => self.open_config(), Cmd::Do(a) => self.act(a), Cmd::Exit => { self.quit(); return }
            Cmd::Pick(c, i, v) => { let tab = self.config.as_ref().map_or(0, |c| c.tab); if let Row::Pick(_, _, get) = page(tab)[c][i] { self.edit(|s| *get(s) = v) } }
        }
        self.sync();
    }

    fn ask(&mut self, what: Ask) {
        let owner = if what == Ask::Folder { self.config.as_ref().map_or(self.main.h, |c| c.w.h) } else { self.focus_window() };
        LATER.with(|l| l.borrow_mut().push((owner, what)));
    }
    fn toggle_info(&mut self) {
        if !self.player.loaded { return }
        if self.info.take().is_some() { self.stop(T_INFO) } else { self.info = Some(self.player.details()); self.after(T_INFO, 1000) }
        self.over.dirty = true;
    }
    pub fn step_volume(&mut self, d: f64) {
        let v = (self.player.volume + d).clamp(0.0, 100.0);
        self.player.set_volume(v);
        self.player.notice = Some(Notice::Text(format!("Volumen {v:.0} %")));
        self.sync();
    }
    fn top(&self, on: bool) { unsafe { let _ = SetWindowPos(self.main.h, if on { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }

    pub fn maximize(&mut self) {
        if FULL.get() { return self.fullscreen() }
        unsafe { let _ = ShowWindow(self.main.h, if IsZoomed(self.main.h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); }
    }
    pub fn fullscreen(&mut self) {
        let h = self.main.h;
        unsafe {
            if !FULL.get() {
                self.before.length = size_of::<WINDOWPLACEMENT>() as u32;
                let _ = GetWindowPlacement(h, &mut self.before);
                FULL.set(true);
                SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN | WS_MINIMIZEBOX).0 as _);
                let m = win::monitor(h).0;
                let _ = SetWindowPos(h, None, m.left, m.top, m.right - m.left, m.bottom - m.top, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE);
            } else {
                FULL.set(false);
                SetWindowLongPtrW(h, GWL_STYLE, (FRAME | WS_VISIBLE).0 as _);
                let _ = SetWindowPlacement(h, &self.before);
                let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        self.placed = Default::default();
        self.over.dirty = true;
        self.layout();
        self.show_panel();
    }

    /// Vuelve a dibujar los controles; se usa en las pruebas.
    pub fn repaint(&mut self) { self.over.dirty = true }
    fn check_update(&mut self, manual: bool) {
        self.update = Status::Checking;
        let target = id(self.main.h);
        std::thread::spawn(move || {
            // Primero la reproducción; después, la red.
            if !manual { std::thread::sleep(std::time::Duration::from_secs(5)) }
            let s = update::check(manual);
            FROM_ENGINE.lock().unwrap().push_back(Ev::Update(s));
            unsafe { let _ = PostMessageW(hwnd(target), WM_ENGINE, WPARAM(0), LPARAM(0)); }
        });
    }
    fn update_click(&mut self) {
        match self.update {
            Status::Ready(..) => { self.restart = true; self.quit() }
            Status::Available(_) => unsafe { ShellExecuteW(self.main.h, w!("open"), &HSTRING::from(update::PAGE), None, None, SW_SHOWNORMAL); },
            Status::Checking => {}
            _ => { self.check_update(true); if let Some(c) = &mut self.config { c.w.dirty = true } }
        }
    }
    fn refresh_defaults(&mut self) { self.defaults = assoc::current(); if let Some(c) = &mut self.config { c.w.dirty = true } }
    /// Anota el tamaño normal de la ventana, aunque ahora esté maximizada o en pantalla completa.
    fn keep_size(&mut self) {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if FULL.get() { p = self.before } else if unsafe { GetWindowPlacement(self.main.h, &mut p) }.is_err() { return }
        let (r, k) = (p.rcNormalPosition, self.main.scale);
        let hidden = !FULL.get() && unsafe { !IsWindowVisible(self.main.h).as_bool() };
        let s = &mut self.player.settings;
        (s.window_width, s.window_height) = ((r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k);
        s.maximized = if hidden { self.zoomed } else { p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || (p.showCmd == SW_SHOWMINIMIZED.0 as u32 && p.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0) };
    }
    /// Estado de las actualizaciones y el botón que le corresponde.
    fn update_text(&self) -> (String, &'static str) {
        let v = update::version();
        match &self.update {
            Status::Idle => (format!("Versión {v}"), "Buscar ahora"), Status::Checking => (format!("Versión {v} · Buscando…"), ""), Status::Latest => (format!("Versión {v} · Estás al día"), "Buscar ahora"),
            Status::Failed => (format!("Versión {v} · No se pudo comprobar"), "Reintentar"), Status::Ready(n, _) => (format!("Versión {n} descargada"), "Reiniciar y actualizar"), Status::Available(n) => (format!("Hay una versión nueva: {n}"), "Descargar"),
        }
    }

    pub fn quit(&mut self) {
        READY.set(false);
        self.close_popups(0);
        if self.config.is_some() { self.close_config(false) }
        self.keep_size();
        unsafe {
            let _ = ShowWindow(self.over.h, SW_HIDE);
            for g in &self.glass { let _ = ShowWindow(g.0, SW_HIDE); }
            let _ = ShowWindow(self.main.h, SW_HIDE);
            self.player.close();
            if let Status::Ready(_, f) = &self.update { if self.restart || self.player.settings.auto_update { update::install(f, self.restart); } }
            PostQuitMessage(0);
        }
    }

    // ------------------------------------------------------------ teclado
    pub fn key(&mut self, from: isize, k: u16) {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
        if unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 } && VIRTUAL_KEY(k) != VK_TAB { return }
        self.shortcut(from, k, ctrl)
    }
    pub fn shortcut(&mut self, from: isize, k: u16, ctrl: bool) {
        let vk = VIRTUAL_KEY(k);
        if !self.popups.is_empty() { return self.popup_key(vk) }
        if self.config.is_some() { if self.config.as_ref().is_some_and(|c| id(c.w.h) == from) { self.config_key(vk) } return }
        let step = self.player.settings.step_seconds();
        match (ctrl, vk) {
            (true, VK_O) => self.ask(Ask::Open), (true, VK_S) => self.open_config(),
            (true, _) => return,
            (_, VK_SPACE) => if !self.player.loaded && self.player.items.is_empty() { self.ask(Ask::Open) } else { self.player.toggle() }, (_, VK_S) => self.player.stop(), (_, VK_PRIOR) => self.player.previous(), (_, VK_NEXT) => self.player.next(),
            (_, VK_LEFT) => self.player.seek(-step), (_, VK_RIGHT) => self.player.seek(step),
            (_, VK_UP) => self.step_volume(5.0), (_, VK_DOWN) => self.step_volume(-5.0),
            (_, VK_OEM_PERIOD) => self.player.frame(), (_, VK_RETURN) | (_, VK_F) => if self.player.loaded { self.fullscreen() },
            (_, VK_ESCAPE) => if FULL.get() && self.player.loaded { self.fullscreen() },
            (_, VK_I) => self.toggle_info(), (_, VK_R) => self.player.rotate(), (_, VK_M) => self.player.toggle_mute(), (_, VK_L) => self.toggle_list(),
            (_, VK_C) => self.player.capture(), (_, VK_V) => self.player.toggle_subs(), (_, VK_APPS) => self.menu(None),
            _ => return,
        }
        self.sync();
    }

    // ------------------------------------------------------------ ratón
    pub fn mouse(&mut self, h: isize, m: Mouse, px: i32, py: i32) {
        if let Some(n) = self.popups.iter().position(|p| id(p.w.h) == h) { return self.popup_mouse(n, m, py) }
        if m != Mouse::Move && m != Mouse::Up && !self.popups.is_empty() { return self.close_popups(0) }
        if let Some(c) = self.config.as_ref().filter(|c| id(c.w.h) != h) {
            // La configuración es modal: un clic fuera la trae al frente.
            if m != Mouse::Move { unsafe { let _ = SetForegroundWindow(c.w.h); } }
            return;
        }
        let (is_over, is_list) = (id(self.over.h) == h, self.list.as_ref().is_some_and(|l| id(l.w.h) == h));
        let Some(w) = self.win(h) else { return };
        let (x, y) = (px as f32 / w.scale, py as f32 / w.scale);
        let moved = (x - w.mouse.0).abs() + (y - w.mouse.1).abs() > 0.9;
        w.mouse = (x, y);
        let hit = w.at(x, y);
        let slide = w.pressed.filter(|a| a.slider()).and_then(|a| w.hits.iter().find(|(_, b)| *b == a).copied());
        match m {
            Mouse::Move => {
                if w.hover != hit.map(|h| h.1) || hit.is_some_and(|h| h.1.slider()) || slide.is_some() { w.hover = hit.map(|h| h.1); w.dirty = true }
                if let Some((a, s)) = slide { return self.slide(s, a, x, true) }
                if is_list && moved { self.show_panel() }
                if !is_over { return }
                if moved { self.show_panel(); self.hint(hit) }
                if self.down.is_none() {
                    CURSOR.set(Some(match self.edge(x, y) { HTLEFT | HTRIGHT => IDC_SIZEWE, HTTOP | HTBOTTOM => IDC_SIZENS, HTBOTTOMLEFT | HTTOPRIGHT => IDC_SIZENESW, HTBOTTOMRIGHT | HTTOPLEFT => IDC_SIZENWSE, _ => IDC_ARROW }));
                } else if let Some((dx, dy)) = self.down.filter(|_| !FULL.get() && self.player.loaded) {
                    if (x - dx).abs() + (y - dy).abs() > 5.0 { self.down = None; self.native(HTCAPTION) }
                }
            }
            Mouse::Down | Mouse::Double => {
                if is_over {
                    unsafe { if GetForegroundWindow() != self.focus_window() && self.opts.activate { let _ = SetForegroundWindow(self.focus_window()); } }
                    let e = if self.player.loaded { self.edge(x, y) } else { 0 };
                    if e != 0 { return self.native(e) }
                }
                if is_over && hit.is_some_and(|h| h.1.still()) {
                    // El panel hace de barra de título: se arrastra, y con doble clic se maximiza.
                    if m == Mouse::Double { self.down = None; if self.player.loaded { return self.maximize() } return }
                    self.down = Some((x, y));
                    unsafe { SetCapture(self.over.h); }
                } else if let Some((a, act)) = hit {
                    if m == Mouse::Double && is_list { if let Act::ListRow(i) = act { self.player.go(i); return self.sync() } }
                    let w = self.win(h).unwrap();
                    w.pressed = Some(act);
                    unsafe { SetCapture(w.h); }
                    if act.slider() { self.slide(act, a, x, true) }
                } else if is_over {
                    if self.open != Open::None { self.open = Open::None; self.over.dirty = true; return }
                    if m == Mouse::Double { self.down = None; if self.player.loaded { return self.fullscreen() } return }
                    self.down = Some((x, y));
                    unsafe { SetCapture(self.over.h); }
                }
            }
            Mouse::Up => {
                let pressed = w.pressed.take();
                w.dirty = true;
                self.down = None;
                unsafe { let _ = ReleaseCapture(); }
                if let Some((a, s)) = slide { self.slide(s, a, x, false) }
                else if let Some(a) = pressed.filter(|a| hit.is_some_and(|h| h.1 == *a)) { self.act(a) }
            }
            Mouse::Right => if is_over {
                // Con el foco en la ventana, el menú se cierra al pulsar en otra aplicación.
                unsafe { if self.opts.activate { let _ = SetForegroundWindow(self.focus_window()); } }
                self.menu(Some((x, y)))
            },
        }
    }

    fn edge(&self, x: f32, y: f32) -> u32 {
        if !self.player.loaded || FULL.get() || unsafe { IsZoomed(self.main.h).as_bool() } { return 0 }
        const M: f32 = 6.0;
        let (w, h) = self.over.size();
        match (x < M, x > w - M, y < M, y > h - M) {
            (true, _, true, _) => HTTOPLEFT, (_, true, true, _) => HTTOPRIGHT, (true, _, _, true) => HTBOTTOMLEFT, (_, true, _, true) => HTBOTTOMRIGHT,
            (_, _, true, _) => HTTOP, (.., true) => HTBOTTOM, (true, ..) => HTLEFT, (_, true, ..) => HTRIGHT, _ => 0,
        }
    }
    /// Mueve o cambia de tamaño la ventana como si se hubiera pulsado su borde.
    fn native(&self, hit: u32) { unsafe { let _ = ReleaseCapture(); let _ = PostMessageW(self.main.h, WM_NCLBUTTONDOWN, WPARAM(hit as _), LPARAM(0)); } }

    fn slide(&mut self, s: Act, a: R, x: f32, dragging: bool) {
        let t = ((x - a.x) / a.w).clamp(0.0, 1.0) as f64;
        match s {
            Act::Seek => { let to = t * self.player.duration; self.player.time = to; self.player.seek_to(to, dragging) }
            Act::Volume => self.player.set_volume((t * 100.0).round()),
            Act::Slide(c, i) => self.delay(c, i, ((t * 4000.0 - 2000.0) / 50.0).round() as i32 * 50),
            _ => {}
        }
        self.over.dirty = true;
    }

    fn hint(&mut self, hit: Option<(R, Act)>) {
        let new = hit.filter(|h| self.popups.is_empty() && !tip(h.1).is_empty()).map(|h| (h.1, h.0));
        if new.map(|n| n.0) != self.tip.map(|n| n.0) { self.tip = new; self.tip_on = false; self.over.dirty = true; if new.is_some() { self.after(T_TIP, 500) } }
    }

    // ------------------------------------------------------------ menús
    pub fn menu(&mut self, at: Option<(f32, f32)>) {
        self.close_popups(0);
        let p = &self.player;
        let on = p.loaded;
        let tracks = if on { p.tracks() } else { vec![] };
        let of = |k: &str| tracks.iter().filter(|t| t.kind == k).map(|t| Item { checked: t.selected, ..item(&t.label, "", true, Cmd::Track(k.into(), t.id.clone())) }).collect::<Vec<_>>();
        let mut subs = of("sub");
        if on { subs.push(item("Cargar desde archivo…", "", true, Cmd::LoadSub)) }
        let chapters = if on { p.chapters() } else { vec![] };
        let mut s = p.settings.clone();
        let boosts = BOOSTS.iter().enumerate().map(|(i, (t, get))| Item { checked: *get(&mut s), ..item(t, "", true, Cmd::Do(Act::Boost(i))) }).collect();
        let items = vec![item("Abrir…", "Ctrl+O", true, Cmd::Open), line(),
            item(if on && !p.paused { "Pausa" } else { "Reproducir" }, "Espacio", on || !p.items.is_empty(), Cmd::Toggle), item("Detener", "S", on, Cmd::Stop),
            item("Anterior", "Re Pág", p.index.is_some_and(|i| i > 0), Cmd::Prev), item("Siguiente", "Av Pág", p.has_next(), Cmd::Next),
            group("Capítulo", chapters.iter().enumerate().map(|(i, c)| item(c, "", true, Cmd::Chapter(i))).collect()), line(),
            group("Pista de audio", of("audio")), group("Subtítulos", subs), group("Pista de vídeo", of("video")), group("Mejoras", boosts), line(),
            item("Información", "I", on, Cmd::Info), Item { checked: FULL.get(), ..item("Pantalla completa", "Entrar", true, Cmd::Full) }, item("Rotar", "R", on, Cmd::Rotate),
            Item { checked: p.looping, ..item("Repetir", "", true, Cmd::Do(Act::Loop)) }, item("Capturar fotograma", "C", on, Cmd::Do(Act::Shot)), item("Configuración", "Ctrl+S", true, Cmd::Config), line(),
            item("Salir", "Alt+F4", true, Cmd::Exit)];
        let (x, y) = at.unwrap_or((40.0, 40.0));
        let k = self.over.scale;
        self.popup(items, self.placed.left + (x * k) as i32, self.placed.top + (y * k) as i32, 216.0, false);
    }

    fn popup(&mut self, items: Vec<Item>, x: i32, y: i32, width: f32, combo: bool) {
        let owner = self.config.as_ref().map_or(self.over.h, |c| c.w.h);
        let k = self.over.scale;
        let width = if combo { width } else { items.iter().map(|i| self.gfx.text_width(&i.label, 12.5, false) + self.gfx.text_width(i.key, 11.5, false) + 70.0).fold(width, f32::max).min(520.0) };
        let height = Popup::total(&items).min(if combo { 266.0 } else { 640.0 });
        let work = win::monitor(self.main.h).1;
        let (pw, ph) = ((width * k) as i32, (height * k) as i32);
        let (x, y) = (x.min(work.right - pw).max(work.left), y.min(work.bottom - ph).max(work.top));
        let Ok(h) = create(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "Menú", RECT { left: x, top: y, right: x + pw, bottom: y + ph }, owner) else { return };
        let mut w = self.glazed(h, 18.0);
        w.scale = k;
        self.popups.push(Popup { w, items, sel: None, scroll: 0.0 });
        self.redraw();
        unsafe { let _ = SetWindowPos(h, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW); }
    }
    pub fn close_popups(&mut self, keep: usize) {
        while self.popups.len() > keep { let p = self.popups.pop().unwrap(); let h = p.w.h; drop(p); unsafe { let _ = DestroyWindow(h); } }
    }
    fn open_sub(&mut self, n: usize, i: usize) {
        self.close_popups(n + 1);
        let p = &self.popups[n];
        let (a, wr) = (p.row(i), win::window_rect(p.w.h));
        let sub = p.items[i].sub.clone();
        if !sub.is_empty() { self.popup(sub, wr.right + 2, wr.top + ((a.y - POP) * p.w.scale) as i32, 150.0, false) }
    }
    fn choose(&mut self, n: usize, i: usize) {
        let it = self.popups[n].items[i].clone();
        if !it.on { return }
        if !it.sub.is_empty() { return self.open_sub(n, i) }
        self.close_popups(0);
        self.run(it.cmd);
    }
    fn popup_mouse(&mut self, n: usize, m: Mouse, py: i32) {
        let p = &mut self.popups[n];
        let at = p.find(py as f32 / p.w.scale);
        match m {
            Mouse::Move if at != p.sel => { p.sel = at; p.w.dirty = true; match at { Some(i) => self.open_sub(n, i), None => self.close_popups(n + 1) } }
            Mouse::Up => if let Some(i) = at { self.choose(n, i) },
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
                for _ in 0..len { i = (i + d) % len; if p.items[i].on { break } }
                p.sel = Some(i);
                let (a, h) = (p.row(i), p.w.size().1);
                if a.y < 0.0 { p.scroll += a.y } else if a.y + a.h > h { p.scroll += a.y + a.h - h }
                p.w.dirty = true;
            }
            VK_RETURN | VK_SPACE | VK_RIGHT => if let Some(i) = p.sel { if k != VK_RIGHT || !p.items[i].sub.is_empty() { self.choose(n, i) } },
            VK_LEFT if n > 0 => self.close_popups(n),
            VK_ESCAPE => self.close_popups(n),
            _ => {}
        }
    }

    // ------------------------------------------------------------ lista y configuración
    /// Ventana sin bordes con vidrio y esquinas curvas.
    fn glazed(&self, h: HWND, radius: f32) -> Win {
        win::decorate(h, Backdrop::None);
        Win { pane: self.blur.as_ref().and_then(|b| b.pane(h).ok()), radius, ..Win::new(h) }
    }
    pub fn toggle_list(&mut self) {
        self.over.dirty = true;
        if let Some(l) = self.list.take() { let h = l.w.h; drop(l); unsafe { let _ = DestroyWindow(h); } return }
        let Ok(h) = create(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "Lista de reproducción", RECT::default(), self.over.h) else { return };
        unsafe { DragAcceptFiles(h, true); }
        self.list = Some(List { w: Win { scale: self.over.scale, ..self.glazed(h, 24.0) }, scroll: 0.0, sel: self.player.index, at: None });
        self.show_panel();
        self.find_lengths();
    }
    /// Averigua en otro hilo cuánto dura cada video de la lista.
    fn find_lengths(&mut self) {
        if self.list.is_none() { return }
        let new: Vec<String> = self.player.items.iter().filter(|f| !f.contains("://") && !self.lengths.contains_key(*f)).cloned().collect();
        if new.is_empty() { return }
        for f in &new { self.lengths.insert(f.clone(), None); }
        let target = id(self.main.h);
        std::thread::spawn(move || {
            unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
            for f in new {
                let Some(t) = win::video_length(&f) else { continue };
                FROM_ENGINE.lock().unwrap().push_back(Ev::Length(f, t));
                unsafe { let _ = PostMessageW(hwnd(target), WM_ENGINE, WPARAM(0), LPARAM(0)); }
            }
        });
    }

    pub fn open_config(&mut self) {
        if self.config.is_some() { return }
        let (r, k, work) = (win::window_rect(self.main.h), self.main.scale, win::monitor(self.main.h).1);
        // La misma medida para todas las secciones.
        let (w, h) = ((880.0 * k) as i32, (596.0 * k) as i32);
        let y = ((r.top + r.bottom - h) / 2).min(work.bottom - h).max(work.top);
        let x = if self.opts.at.is_some() { (r.left + r.right - w) / 2 } else { ((r.left + r.right - w) / 2).min(work.right - w).max(work.left) };
        let Ok(h) = create(WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "Configuración de VibePlayer", RECT { left: x, top: y, right: x + w, bottom: y + h }, self.focus_window()) else { return };
        CONFIG.set(id(h));
        self.config = Some(Config { w: self.glazed(h, 28.0), tab: 0, old: self.player.settings.clone(), focus: None });
        self.refresh_defaults();
        self.redraw();
        unsafe { let _ = ShowWindow(h, if self.opts.activate { SW_SHOW } else { SW_SHOWNOACTIVATE }); }
    }
    pub fn close_config(&mut self, accept: bool) {
        self.close_popups(0);
        let Some(c) = self.config.take() else { return };
        CONFIG.set(0);
        let (h, old) = (c.w.h, c.old);
        drop(c.w);
        if accept { self.player.settings.save() } else { self.edit(|s| *s = Settings { volume: s.volume, window_width: s.window_width, window_height: s.window_height, maximized: s.maximized, ..old }) }
        unsafe { if self.opts.activate { let _ = SetForegroundWindow(self.focus_window()); } let _ = DestroyWindow(h); }
    }
    /// Cambia los ajustes y los aplica al momento.
    pub fn edit(&mut self, f: impl FnOnce(&mut Settings)) {
        let top = self.player.settings.on_top;
        f(&mut self.player.settings);
        let s = &self.player.settings;
        if s.on_top != top { self.top(s.on_top) }
        self.gfx.set_font(&s.ui_font);
        self.player.apply();
        self.over.dirty = true;
        self.over.dirty = true;
        if let Some(l) = &mut self.list { l.w.dirty = true }
        if let Some(c) = &mut self.config { c.w.dirty = true }
    }
    fn delay(&mut self, c: usize, i: usize, ms: i32) {
        let tab = self.config.as_ref().map_or(0, |c| c.tab);
        if let Row::Delay(get) = page(tab)[c][i] { self.edit(|s| *get(s) = ms.clamp(-2000, 2000)) }
    }
    fn row(&mut self, col: usize, i: usize) {
        let Some(c) = &self.config else { return };
        match &page(c.tab)[col][i] {
            Row::Check(_, get) => self.edit(|s| { let v = get(s); *v = !*v }),
            Row::Folder => self.ask(Ask::Folder),
            Row::Update => self.update_click(),
            Row::Pick(_, options, get) => {
                let Some((a, _)) = c.w.hits.iter().find(|h| h.1 == Act::Row(col, i)).copied() else { return };
                let (wr, k) = (win::window_rect(c.w.h), c.w.scale);
                let now = get(&mut self.player.settings).clone();
                let items = options.iter().map(|o| Item { checked: *o == now, ..item(o, "", true, Cmd::Pick(col, i, o.to_string())) }).collect();
                self.popup(items, wr.left + (a.x * k) as i32, wr.top + ((a.y + a.h + 4.0) * k) as i32, a.w, true);
            }
            _ => {}
        }
    }
    fn config_key(&mut self, k: VIRTUAL_KEY) {
        let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
        let Some(c) = &mut self.config else { return };
        let all: Vec<Act> = c.w.hits.iter().map(|h| h.1).filter(|a| *a != Act::Nothing).collect();
        let now = c.focus.and_then(|f| all.iter().position(|a| *a == f));
        match k {
            VK_ESCAPE => self.close_config(false),
            VK_TAB if !all.is_empty() => {
                c.focus = Some(all[match (now, back) { (None, false) => 0, (None, true) => all.len() - 1, (Some(i), false) => (i + 1) % all.len(), (Some(i), true) => (i + all.len() - 1) % all.len() }]);
                c.w.dirty = true;
            }
            VK_SPACE | VK_RETURN => match c.focus { Some(a) => self.act(a), None if k == VK_RETURN => self.close_config(true), _ => {} },
            VK_LEFT | VK_RIGHT => if let Some(Act::Slide(col, i)) = c.focus {
                if let Row::Delay(get) = page(c.tab)[col][i] { let v = *get(&mut self.player.settings); self.delay(col, i, v + if k == VK_LEFT { -50 } else { 50 }) }
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------ dibujo
    pub fn redraw(&mut self) {
        let mut ok = true;
        if self.main.dirty { let blank = Win::new(self.main.h); let mut w = std::mem::replace(&mut self.main, blank); ok &= w.paint(&self.gfx, |g, ww, hh, _| { if !self.player.loaded { self.draw_idle(g, ww, hh) } vec![] }); self.main = w }
        if self.over.dirty {
            self.place_glass();
            let blank = Win::new(self.over.h);
            let mut w = std::mem::replace(&mut self.over, blank);
            let mouse = w.mouse;
            ok &= w.paint(&self.gfx, |g, ww, hh, h| self.draw_over(g, ww, hh, h, mouse));
            self.over = w;
            OVER_HITS.with(|h| { let mut h = h.borrow_mut(); h.clear(); h.extend(self.over.hits.iter().map(|(r, _)| *r)); });
        }
        if let Some(mut l) = self.list.take_if(|l| l.w.dirty) { let (scroll, sel) = (l.scroll, l.sel); ok &= l.w.paint(&self.gfx, |g, w, h, o| self.draw_list(g, w, h, o, scroll, sel)); self.list = Some(l) }
        if let Some(mut c) = self.config.take_if(|c| c.w.dirty) {
            let mut s = self.player.settings.clone();
            let look = Look { tab: c.tab, focus: c.focus, update: self.update_text(), defaults: &self.defaults };
            ok &= c.w.paint(&self.gfx, |g, w, h, o| draw_config(g, w, h, o, &mut s, look));
            self.config = Some(c);
        }
        for i in 0..self.popups.len() {
            if !self.popups[i].w.dirty { continue }
            let mut p = self.popups.remove(i);
            let blank = Win::new(p.w.h);
            let mut w = std::mem::replace(&mut p.w, blank);
            ok &= w.paint(&self.gfx, |g, ww, hh, _| draw_popup(g, ww, hh, &p, popup_rows(&p, ww)));
            p.w = w;
            self.popups.insert(i, p);
        }
        if !ok { self.recover() }
    }
    /// Si la tarjeta gráfica se reinicia, se vuelven a crear las superficies.
    fn recover(&mut self) {
        let Ok(g) = Gfx::new(&self.player.settings.ui_font) else { return };
        let wins = [&mut self.main, &mut self.over].into_iter().chain(self.list.as_mut().map(|l| &mut l.w)).chain(self.config.as_mut().map(|c| &mut c.w)).chain(self.popups.iter_mut().map(|p| &mut p.w));
        for w in wins { w.surf = None; w.dirty = true }
        self.gfx = g;
        self.after(T_TIP, 200);
    }

    /// Fondo de la ventana sin video; el panel lo desenfoca.
    fn draw_idle(&self, g: &Gfx, w: f32, h: f32) {
        g.idle_art(r(0.0, 0.0, w, h));
    }

    fn draw_over(&self, g: &Gfx, w: f32, h: f32, hover: Option<Act>, mouse: (f32, f32)) -> Vec<(R, Act)> {
        let (p, a) = (&self.player, self.areas(w, h));
        let mut hits = vec![];
        if let Some(n) = &self.osd {
            piece(g, a.osd, 22.0);
            if let Notice::Text(t) = n { g.text(t, a.osd, 16.0, false, Align::Center, INK) } else {
                let (x, y) = a.osd.mid();
                g.circle(x, y, 23.0, Paint::Fill, ACCENT);
                g.glyph(match n { Notice::Play => '\u{E768}', Notice::Pause => '\u{E769}', _ => '\u{E722}' }, r(x - 23.0, y - 23.0, 46.0, 46.0), 20.0, INK);
            }
        }
        if let Some(l) = &self.info {
            piece(g, a.info, 22.0);
            g.text("Información", r(a.info.x + 20.0, a.info.y + 13.0, 200.0, 22.0), 14.0, true, Align::Left, INK);
            for (i, t) in l.iter().enumerate() { g.text(t, r(a.info.x + 20.0, a.info.y + 42.0 + 22.0 * i as f32, a.info.w - 22.0, 22.0), 13.0, false, Align::Left, INK) }
        }
        if !self.panel { return hits }

        piece(g, a.panel, 30.0);
        hits.push((a.panel, Act::Nothing));
        let (left, right) = (a.panel.x + 22.0, a.panel.x + a.panel.w - 22.0);
        g.text(&clock(p.time), r(left, a.seek.y, 90.0, a.seek.h), 12.5, false, Align::Left, INK);
        g.text(&clock(p.duration), r(right - 90.0, a.seek.y, 90.0, a.seek.h), 12.5, false, Align::Right, SOFT);
        track(g, a.seek, p.time / p.duration.max(0.001), ACCENT, if !p.loaded { 0.0 } else if hover == Some(Act::Seek) { 9.0 } else { 8.0 });
        if p.loaded { hits.push((a.seek, Act::Seek)) }

        let y = a.panel.y + 45.0;
        // En una ventana pequeña quedan los botones básicos; los demás están en el menú y en los atajos.
        let (small, gap) = (a.small, if a.panel.w > 1044.0 { 6.0 } else { 0.0 });
        let mut button = |x: f32, bw: f32, act: Act, ch: char, size: f32, on: bool, c: u32| {
            let b = r(x, y + 6.0, bw, 40.0);
            let disc = r(x + (bw - bw.min(40.0)) / 2.0, b.y + if bw < 40.0 { (40.0 - bw) / 2.0 } else { 0.0 }, bw.min(40.0), bw.min(40.0));
            if hover == Some(act) { g.pill(disc, 20.0, if act == Act::Close { ACCENT } else { 0x33FFFFFF }) } else if on { g.pill(disc, 20.0, 0x2BFFFFFF) }
            if ch == ' ' { g.icon("M2 2.5V14.5M6 2.8L15 8.5L6 14.2Z", r(b.x + 11.5, b.y + 11.5, 17.0, 17.0), 17.0, Paint::Stroke(1.4), c) } else { g.glyph(ch, b, size, c) }
            hits.push((b, act));
            x + bw + gap
        };
        let mid = a.panel.x + a.panel.w / 2.0;
        let play = if p.loaded && !p.paused { '\u{E769}' } else { '\u{E768}' };
        let lit = |on: bool| if on { ROSE } else { INK };
        let start = mid - 34.0 - if small { 40.0 } else { 3.0 * (40.0 + gap) + gap };
        if !small { let x = button(start, 40.0, Act::Boosts, '\u{E9E9}', 17.0, self.open == Open::Boosts, INK); button(x, 40.0, Act::Stop, '\u{E71A}', 17.0, false, INK); }
        button(mid - 74.0 - gap, 40.0, Act::Prev, '\u{E892}', 17.0, false, INK);
        let x = button(mid + 34.0 + gap, 40.0, Act::Next, '\u{E893}', 17.0, false, INK);
        if !small { let x = button(x, 40.0, Act::Frame, ' ', 17.0, false, INK); button(x, 40.0, Act::List, '\u{E8FD}', 17.0, self.list.is_some(), INK); }

        // Botones de la ventana, volumen y repetir, de derecha a izquierda.
        let bw = if small { 30.0 } else { 34.0 };
        // Sin vídeo no hay ventana que minimizar o maximizar: en la barra solo queda cerrar.
        let big = FULL.get() || unsafe { IsZoomed(self.main.h).as_bool() };
        let controls: Vec<(char, Act)> = if p.loaded { vec![('\u{E921}', Act::Min), (if big { '\u{E923}' } else { '\u{E922}' }, Act::Max), ('\u{E8BB}', Act::Close)] } else { vec![('\u{E8BB}', Act::Close)] };
        let mut x = right + 8.0 - controls.len() as f32 * bw;
        for (i, (ch, act)) in controls.into_iter().enumerate() { button(x + bw * i as f32, bw, act, ch, 10.0, false, INK); }
        x -= 7.0;
        g.rect(r(x, y + 15.0, 1.0, 22.0), 0x33FFFFFF);
        x -= 6.0;
        let (quiet, sound) = (if p.muted { '\u{E74F}' } else { '\u{E767}' }, if small { Act::Sound } else { Act::Mute });
        if small {
            button(x - 40.0, 40.0, sound, quiet, 17.0, self.open == Open::Sound, lit(p.muted));
            button(x - 80.0, 40.0, Act::List, '\u{E8FD}', 17.0, self.list.is_some(), INK);
        } else {
            let v = r(x - 78.0, y + 6.0, 72.0, 40.0);
            button(v.x - 42.0, 40.0, sound, quiet, 17.0, false, lit(p.muted));
            button(v.x - 82.0 - gap, 40.0, Act::Loop, '\u{E72C}', 17.0, p.looping, lit(p.looping));
            track(g, v, if p.muted { 0.0 } else { p.volume / 100.0 }, INK, if hover == Some(Act::Volume) { 7.0 } else { 0.0 });
            hits.push((v, Act::Volume));
        }

        // Título y, a su lado, lo que depende del video abierto.
        let extra = if p.loaded && !small { 126.0 + 2.0 * gap } else { 0.0 };
        let name = p.name();
        let name = name.as_deref().unwrap_or("VibePlayer");
        let edge = if small { mid - 82.0 } else { start - 6.0 };
        let nw = g.text_width(name, 14.0, true).min(edge - left - extra).min(260.0);
        let t = r(left, y + 6.0, nw, 40.0);
        g.text(name, t, 14.0, true, Align::Left, INK);
        hits.push((t, Act::Name));
        if extra > 0.0 {
            let mut x = left + nw + 6.0;
            for (act, ch, on, c) in [(Act::Info, '\u{E946}', self.info.is_some(), INK), (Act::Shot, '\u{E722}', false, INK), (Act::Subs, '\u{E7F0}', false, lit(p.subs))] {
                let b = r(x, y + 6.0, 40.0, 40.0);
                if hover == Some(act) { g.pill(b, 20.0, 0x33FFFFFF) } else if on { g.pill(b, 20.0, 0x2BFFFFFF) }
                g.glyph(ch, b, 17.0, c);
                hits.push((b, act));
                x += 40.0 + gap;
            }
        }
        let (cx, cy) = (mid, y + 26.0);
        if hover == Some(Act::Play) { g.circle(cx, cy, 29.0, Paint::Fill, 0x40F5386A) }
        g.circle(cx, cy, 26.0, Paint::Fill, ACCENT);
        g.glyph(play, r(cx - 26.0, y, 52.0, 52.0), 22.0, 0xFFFFFFFF);
        hits.push((r(cx - 26.0, y, 52.0, 52.0), Act::Play));

        let news = match &self.update { Status::Ready(v, _) => format!("Actualizar a {v}"), Status::Available(v) => format!("Descargar {v}"), _ => String::new() };
        if !news.is_empty() && self.open != Open::Boosts {
            let b = r(a.panel.x, a.panel.y - 42.0, g.text_width(&news, 12.5, true) + 32.0, 30.0);
            g.pill(b, 15.0, if hover == Some(Act::Update) { 0xFFFF5C86 } else { ACCENT });
            g.text(&news, b, 12.5, true, Align::Center, 0xFFFFFFFF);
            hits.push((b, Act::Update));
        }
        if self.open == Open::Boosts {
            let b = a.boosts;
            piece(g, b, 22.0);
            hits.push((b, Act::Nothing));
            g.text("Mejoras de imagen y sonido", r(b.x + 20.0, b.y + 14.0, b.w - 30.0, 22.0), 14.0, true, Align::Left, INK);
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
            if hover == Some(Act::Mute) { g.pill(m, 20.0, 0x33FFFFFF) }
            g.glyph(quiet, m, 17.0, lit(p.muted));
            let v = if p.muted { 0.0 } else { p.volume };
            let s = r(b.x + 54.0, b.y, 122.0, 48.0);
            track(g, s, v / 100.0, INK, 7.0);
            g.text(&format!("{v:.0}"), r(b.x + 180.0, b.y, 36.0, 48.0), 13.0, false, Align::Center, INK);
            hits.push((m, Act::Mute));
            hits.push((s, Act::Volume));
        }
        // Avisos: el momento del video bajo el cursor o el nombre del botón.
        let seek = p.loaded && hover == Some(Act::Seek);
        let label = if seek { clock(((mouse.0 - a.seek.x) / a.seek.w).clamp(0.0, 1.0) as f64 * p.duration) } else { self.tip.filter(|_| self.tip_on).map_or("", |t| if t.0 == Act::Name { name } else { tip(t.0) }).into() };
        if !label.is_empty() {
            let tw = (g.text_width(&label, 12.0, false) + 24.0).min(w - 40.0);
            let mid = if seek { mouse.0 } else { self.tip.map_or(0.0, |t| t.1.x + t.1.w / 2.0) };
            let b = r((mid - tw / 2.0).clamp(20.0, (w - tw - 20.0).max(20.0)), a.panel.y - 36.0, tw, 28.0);
            g.pill(b, 14.0, 0xF0211D28);
            g.outline(b, 14.0, 1.0, LINE);
            g.text(&label, r(b.x + 11.0, b.y, b.w - 22.0, b.h), 12.0, false, Align::Center, INK);
        }
        hits
    }

    fn draw_list(&self, g: &Gfx, w: f32, h: f32, hover: Option<Act>, scroll: f32, sel: Option<usize>) -> Vec<(R, Act)> {
        let mut hits = vec![];
        piece(g, r(0.0, 0.0, w, h), 24.0);
        let view = r(0.0, LIST_HEAD, w, h - LIST_HEAD - 10.0);
        g.clip(view, || for (i, f) in self.player.items.iter().enumerate() {
            let row = r(10.0, view.y + LIST_ROW * i as f32 - scroll, w - 20.0, LIST_ROW);
            if row.y + row.h <= view.y || row.y >= view.y + view.h { continue }
            let now = self.player.index == Some(i);
            let fill = if now { 0x80F5386A } else if sel == Some(i) { 0x26FFFFFF } else if hover == Some(Act::ListRow(i)) { 0x1AFFFFFF } else { 0 };
            if fill != 0 { g.pill(r(row.x, row.y + 1.0, row.w, row.h - 2.0), 14.0, fill) }
            let length = self.lengths.get(f).copied().flatten().or(Some(self.player.duration).filter(|d| now && *d > 0.0)).map_or(String::new(), clock);
            let lw = if length.is_empty() { 0.0 } else { g.text_width(&length, 12.0, false) + 12.0 };
            g.text(&player::display(f), r(row.x + 14.0, row.y, row.w - 28.0 - lw, row.h), 13.0, now, Align::Left, INK);
            g.text(&length, r(row.x, row.y, row.w - 14.0, row.h), 12.0, false, Align::Right, if now { INK } else { SOFT });
            let top = row.y.max(view.y);
            hits.push((r(row.x, top, row.w, (row.y + row.h).min(view.y + view.h) - top), Act::ListRow(i)));
        });
        g.text("Lista de reproducción", r(24.0, 8.0, w - 120.0, 40.0), 14.0, true, Align::Left, INK);
        for (i, (ch, a)) in [('\u{E710}', Act::ListAdd), ('\u{E8BB}', Act::ListClose)].into_iter().enumerate() {
            let b = r(w - 80.0 + 34.0 * i as f32, 11.0, 34.0, 34.0);
            if hover == Some(a) { g.pill(b, 17.0, 0x33FFFFFF) }
            g.glyph(ch, b, if i == 0 { 14.0 } else { 11.0 }, INK);
            hits.push((b, a));
        }
        hits
    }
}

fn under(h: HWND) -> bool {
    let mut p = POINT::default();
    unsafe { let _ = GetCursorPos(&mut p); WindowFromPoint(p) == h }
}

/// Texto del aviso de cada botón. El del título es el nombre completo del video.
fn tip(a: Act) -> &'static str {
    match a {
        Act::Info => "Información (I)", Act::Shot => "Capturar fotograma (C)", Act::Subs => "Mostrar subtítulos (V)", Act::Boosts => "Mejoras de imagen y sonido", Act::Stop => "Detener (S)",
        Act::Prev => "Anterior (Re Pág)", Act::Play => "Reproducir/Pausa (Espacio)", Act::Next => "Siguiente (Av Pág)", Act::Frame => "Avanzar un fotograma (.)", Act::List => "Lista de reproducción (L)",
        Act::Loop => "Repetir", Act::Sound => "Volumen (flechas arriba y abajo)", Act::Mute => "Silenciar (M)", Act::Min => "Minimizar", Act::Max => "Maximizar o restaurar", Act::Close => "Cerrar", Act::Name => "-", _ => "",
    }
}

/// Pieza flotante: tinte y borde fino sobre el vidrio.
fn piece(g: &Gfx, a: R, radius: f32) { g.pill(a, radius, GLASS); g.outline(a, radius, 1.0, LINE) }

fn track(g: &Gfx, a: R, t: f64, fill: u32, knob: f32) {
    let (y, x) = (a.y + a.h / 2.0, t.clamp(0.0, 1.0) as f32 * a.w);
    g.pill(r(a.x, y - 3.0, a.w, 6.0), 3.0, 0x33FFFFFF);
    if x > 0.5 { g.pill(r(a.x, y - 3.0, x.max(6.0), 6.0), 3.0, fill) }
    if knob > 0.0 { g.circle(a.x + x, y, knob, Paint::Fill, 0xFFFFFFFF) }
}

/// Interruptor con su texto a la izquierda.
fn check(g: &Gfx, a: R, label: &str, on: bool, hover: bool, focus: bool) {
    let b = r(a.x + a.w - 40.0, a.y + (a.h - 23.0) / 2.0, 40.0, 23.0);
    g.pill(b, 11.5, if on { ACCENT } else if hover { 0x47FFFFFF } else { 0x30FFFFFF });
    g.circle(if on { b.x + 28.5 } else { b.x + 11.5 }, b.y + 11.5, 8.5, Paint::Fill, 0xFFFFFFFF);
    if focus { g.outline(r(b.x - 3.0, b.y - 3.0, 46.0, 29.0), 14.5, 1.5, INK) }
    g.text(label, r(a.x, a.y, a.w - 48.0, a.h), 13.0, false, Align::Left, INK);
}

fn popup_rows(p: &Popup, w: f32) -> Vec<R> {
    let mut y = POP - p.scroll;
    p.items.iter().map(|i| { let h = Popup::height(i); let a = r(POP, y, w - 2.0 * POP, h); y += h; a }).collect()
}
fn draw_popup(g: &Gfx, w: f32, h: f32, p: &Popup, rows: Vec<R>) -> Vec<(R, Act)> {
    piece(g, r(0.0, 0.0, w, h), 18.0);
    g.clip(r(0.0, 5.0, w, h - 10.0), || for (i, (it, a)) in p.items.iter().zip(rows).enumerate() {
        if a.y + a.h < 0.0 || a.y > h { continue }
        if it.line { g.rect(r(a.x + 11.0, a.y + a.h / 2.0, a.w - 22.0, 1.0), LINE); continue }
        let on = p.sel == Some(i);
        if on { g.pill(a, 11.0, ACCENT) }
        let (ink, soft) = if on { (0xFFFFFFFF, 0xFFFFFFFF) } else if it.on { (INK, SOFT) } else { (0xFF837E8D, 0xFF6E6978) };
        let end = r(a.x, a.y, a.w - 11.0, a.h);
        let key = if it.key.is_empty() { 0.0 } else { g.text_width(it.key, 11.5, false) + 8.0 };
        g.text(&it.label, r(a.x + 11.0, a.y, a.w - 22.0 - key - if it.checked || !it.sub.is_empty() { 18.0 } else { 0.0 }, a.h), 12.5, false, Align::Left, ink);
        g.text(it.key, end, 11.5, false, Align::Right, soft);
        let mark = r(end.x + end.w - key - 14.0, a.y, 14.0, a.h);
        if !it.sub.is_empty() { g.glyph('\u{E76C}', mark, 9.0, soft) } else if it.checked { g.glyph('\u{E73E}', mark, 12.0, if on { INK } else { ROSE }) }
    });
    vec![]
}

fn row_height(row: &Row) -> f32 {
    match row { Row::Head(_) => 43.0, Row::Check(..) | Row::Pick(..) => 35.0, Row::Folder | Row::Update => 38.0, Row::Delay(_) => 76.0, Row::Types => 5.0 * 41.0 + 44.0, Row::Associate => 46.0, Row::Note(_) => 19.0 }
}

struct Look<'a> { tab: usize, focus: Option<Act>, update: (String, &'static str), defaults: &'a [bool] }

fn draw_config(g: &Gfx, w: f32, h: f32, hover: Option<Act>, s: &mut Settings, look: Look) -> Vec<(R, Act)> {
    let mut hits = vec![];
    let Look { tab, focus, update, defaults } = look;
    let ring = |a: R, act: Act| if focus == Some(act) { g.outline(r(a.x - 3.0, a.y - 3.0, a.w + 6.0, a.h + 6.0), (a.h / 2.0).min(18.0) + 3.0, 1.5, INK) };
    let whole = r(0.0, 0.0, w, h);
    g.pill(whole, 28.0, 0xD91D1B22);
    g.outline(whole, 28.0, 1.0, LINE);
    g.text("Configuración", r(26.0, 14.0, 300.0, 38.0), 19.0, true, Align::Left, INK);
    let tw = (w - 52.0 - 40.0) / 5.0;
    for (i, (name, icon)) in TABS.into_iter().enumerate() {
        let (b, act) = (r(26.0 + (tw + 10.0) * i as f32, 62.0, tw, 66.0), Act::Tab(i));
        g.pill(b, 18.0, if i == tab { ACCENT } else if hover == Some(act) { 0x2BFFFFFF } else { 0x14FFFFFF });
        g.glyph(icon, r(b.x, b.y + 8.0, b.w, 28.0), 20.0, INK);
        g.text(name, r(b.x, b.y + 37.0, b.w, 20.0), 13.0, i == tab, Align::Center, INK);
        ring(b, act);
        hits.push((b, act));
    }
    let cw = (w - 52.0 - 14.0) / 2.0;
    for (c, rows) in page(tab).into_iter().enumerate() {
        let (cx, mut y) = (26.0 + (cw + 14.0) * c as f32, 146.0);
        let (x, iw) = (cx + 20.0, cw - 40.0);
        // Cada título empieza una tarjeta.
        let heads: Vec<usize> = (0..rows.len()).filter(|i| matches!(rows[*i], Row::Head(_))).chain([rows.len()]).collect();
        let cards: Vec<f32> = heads.windows(2).map(|v| rows[v[0]..v[1]].iter().map(row_height).sum::<f32>() + 11.0).collect();
        let mut card = 0;
        for (i, row) in rows.into_iter().enumerate() {
            let act = Act::Row(c, i);
            let (on, foc, high) = (hover == Some(act), focus == Some(act), row_height(&row));
            // Botón al final de la fila, con el texto a la izquierda.
            let mut side = |text: &str, label: &str| {
                let bw = if label.is_empty() { 0.0 } else { g.text_width(label, 13.0, false) + 32.0 };
                g.text(text, r(x, y, iw - bw - 10.0, 35.0), 13.0, false, Align::Left, INK);
                if bw > 0.0 { let a = r(x + iw - bw, y + 2.0, bw, 32.0); flat(g, a, label, on, false); ring(a, act); hits.push((a, act)) }
            };
            match row {
                Row::Head(t) => {
                    if card > 0 { y += 23.0 }
                    g.pill(r(cx, y, cw, cards[card]), 20.0, 0x0FFFFFFF);
                    g.text(t, r(x, y + 12.0, iw, 24.0), 14.0, true, Align::Left, INK);
                    card += 1;
                }
                Row::Check(t, get) => { let a = r(x, y, iw, 35.0); check(g, a, t, *get(s), on, foc); hits.push((a, act)) }
                Row::Pick(t, _, get) => {
                    g.text(t, r(x, y, iw - 196.0, 35.0), 13.0, false, Align::Left, INK);
                    let a = r(x + iw - 186.0, y + 2.0, 186.0, 31.0);
                    g.pill(a, 15.5, if on { 0x38FFFFFF } else { 0x1FFFFFFF });
                    g.text(get(s), r(a.x + 14.0, a.y, a.w - 44.0, a.h), 13.0, false, Align::Left, INK);
                    g.glyph('\u{E70D}', r(a.x + a.w - 28.0, a.y, 14.0, a.h), 10.0, INK);
                    ring(a, act);
                    hits.push((a, act));
                }
                Row::Delay(get) => {
                    let (v, bar) = (*get(s), Act::Slide(c, i));
                    let a = r(x + 8.0, y, iw - 86.0, 35.0);
                    track(g, a, (v + 2000) as f64 / 4000.0, ACCENT, if hover == Some(bar) || focus == Some(bar) { 9.0 } else { 8.0 });
                    g.text(&format!("{v} ms"), r(x + iw - 70.0, y, 70.0, 35.0), 13.0, true, Align::Right, INK);
                    hits.push((a, bar));
                    let z = r(x, y + 39.0, 112.0, 32.0);
                    flat(g, z, "Restablecer", hover == Some(Act::Zero(c, i)), false);
                    ring(z, Act::Zero(c, i));
                    hits.push((z, Act::Zero(c, i)));
                }
                Row::Types => {
                    let ew = (iw - 24.0) / 4.0;
                    for (n, e) in player::VIDEO.iter().enumerate() {
                        let (a, act) = (r(x + (n % 4) as f32 * (ew + 8.0), y + (n / 4) as f32 * 41.0, ew, 33.0), Act::Ext(n));
                        let (on, name, mine) = (s.video_types.iter().any(|t| t == e), e.to_uppercase(), defaults.get(n) == Some(&true));
                        g.pill(a, 16.5, if on { ACCENT } else if hover == Some(act) { 0x2BFFFFFF } else { 0x17FFFFFF });
                        let nw = g.text_width(&name, 13.0, on);
                        let mut at = a.x + (a.w - nw - if on { 16.0 } else { 0.0 } - if mine { 11.0 } else { 0.0 }) / 2.0;
                        if on { g.glyph('\u{E73E}', r(at, a.y, 11.0, a.h), 11.0, INK); at += 16.0 }
                        g.text(&name, r(at, a.y, nw, a.h), 13.0, on, Align::Left, INK);
                        if mine { g.circle(at + nw + 7.0, a.y + a.h / 2.0, 2.8, Paint::Fill, 0xFFFFFFFF) }
                        ring(a, act);
                        hits.push((a, act));
                    }
                    let a = r(x, y + 5.0 * 41.0 + 4.0, 132.0, 32.0);
                    flat(g, a, if s.video_types.len() < player::VIDEO.len() { "Marcar todos" } else { "Desmarcar todos" }, hover == Some(Act::AllExt), false);
                    ring(a, Act::AllExt);
                    hits.push((a, Act::AllExt));
                    g.circle(a.x + a.w + 17.0, a.y + 16.0, 2.8, Paint::Fill, 0xFFFFFFFF);
                    g.text("ya se abre con VibePlayer", r(a.x + a.w + 27.0, a.y, 200.0, 32.0), 12.0, false, Align::Left, SOFT);
                }
                Row::Associate => {
                    let a = r(x, y + 9.0, iw, 34.0);
                    flat(g, a, "Usar VibePlayer para los marcados", hover == Some(Act::Associate), true);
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
    for (i, (t, a)) in [("Cancelar", Act::Cancel), ("Aceptar", Act::Accept)].into_iter().enumerate() {
        let b = r(w - 26.0 - 206.0 + 108.0 * i as f32, h - 54.0, 98.0, 36.0);
        flat(g, b, t, hover == Some(a), i == 1);
        ring(b, a);
        hits.push((b, a));
    }
    let x = r(w - 58.0, 17.0, 32.0, 32.0);
    g.pill(x, 16.0, if hover == Some(Act::Cancel) { 0x33FFFFFF } else { 0x1FFFFFFF });
    g.glyph('\u{E8BB}', x, 11.0, INK);
    hits.insert(0, (x, Act::Cancel));
    hits
}
fn flat(g: &Gfx, a: R, t: &str, hover: bool, main: bool) {
    g.pill(a, a.h / 2.0, match (main, hover) { (true, false) => ACCENT, (true, true) => 0xFFFF5C86, (_, true) => 0x3DFFFFFF, _ => 0x1FFFFFFF });
    g.text(t, r(a.x + 8.0, a.y, a.w - 16.0, a.h), 13.0, main, Align::Center, INK);
}
