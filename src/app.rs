//! Ventanas e interfaz de VibePlayer.
//!
//! Los mensajes de Windows se convierten en eventos y pasan por una cola: así el estado nunca se toca
//! dos veces a la vez, aunque Windows llame a la ventana mientras se está atendiendo otro evento.
use crate::{assoc, gfx::*, mpv::{Mpv, Msg}, player::{self, Notice, Player}, settings::{self, Settings}, update::{self, Status}, win::{self, Ask, Backdrop}};
use std::{cell::{Cell, RefCell}, collections::VecDeque, sync::Mutex};
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::{DataExchange::COPYDATASTRUCT, Com::{CoInitializeEx, COINIT_APARTMENTTHREADED}, LibraryLoader::GetModuleHandleW, Threading::*};
use windows::Win32::UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*};

const TITLE: f32 = 28.0;
const PANEL: f32 = 88.0;
const ACCENT: u32 = 0xFFF4386B;
const TAB: u32 = 0xFFE5265B;
const INK: u32 = 0xFFF3F5F7;
const SOFT: u32 = 0xFFC3CED6;
const DIM: u32 = 0xFF8D9BA6;
const HEAD: u32 = 0xFFFF4F7B;
const GLASS: u32 = 0xA6141D26;

const PLAY: &str = "M8 4.5L23 14L8 23.5Z";
const PAUSE: &str = "M7 5H12V23H7ZM16 5H21V23H16Z";
const SHOT: &str = "M3 7H9L11 4H17L19 7H25V23H3ZM14 9.5A5.5 5.5 0 1 0 14 20.5A5.5 5.5 0 1 0 14 9.5Z";
const LOGO: &str = "M4 3L20 12L4 21Z";
const CROSS: &str = "M4 4L18 18M18 4L4 18";
const PLUS: &str = "M11 3V19M3 11H19";
const GEAR: &str = "M10 1H14L14.7 4.2L17.2 5.2L20 3.6L22.4 7L20.2 9.3V12L22.8 14L21 17.5L17.8 17.2L15.6 19L15 22.5H10.5L9 19.3L6.7 18L3.5 19L1.5 15.5L3.9 13V10.5L1.3 8.2L3.3 4.8L6.6 5.4L9 4ZM12 8A4 4 0 1 0 12 16A4 4 0 1 0 12 8Z";
const TABS: [(&str, &str); 5] = [("General", GEAR), ("Vídeo", "M1 4H23V20H1ZM7 6V18H17V6ZM3 6V8H5V6ZM3 11V13H5V11ZM3 16V18H5V16ZM19 6V8H21V6ZM19 11V13H21V11ZM19 16V18H21V16Z"),
    ("Audio", "M2 8H7L14 2V22L7 16H2ZM17 7H19V17H17Z"), ("Subtítulos", "M2 3H22V16H17V21L11 16H2Z"), ("Archivos", "M2 4H10L12 7H22V20H2ZM10 10V17L16 13.5Z")];

// ---------------------------------------------------------------- eventos

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mouse { Move, Down, Up, Double, Right }

pub enum Ev {
    Key(isize, u16), Mouse(isize, Mouse, i32, i32), Wheel(isize, f32), Leave(isize), Timer(usize), Layout, Resized(isize), Paint(isize),
    Drop(isize, Vec<String>), Engine(std::result::Result<Mpv, String>), Mpv(Msg), Asked(Ask, Vec<String>), Close(isize), Inactive, Scale(isize, f32), Update(Status), Sized, Focus(isize), Launched(Vec<String>),
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static LATER: RefCell<Vec<(HWND, Ask)>> = const { RefCell::new(Vec::new()) };
    // Datos que hay que contestar a Windows en el acto, sin pasar por la cola.
    static MAIN: Cell<isize> = const { Cell::new(0) };
    static OVERLAY: Cell<isize> = const { Cell::new(0) };
    static LIST: Cell<isize> = const { Cell::new(0) };
    static CONFIG: Cell<isize> = const { Cell::new(0) };
    /// Ancho de los botones de la barra de título; lo demás sirve para mover la ventana.
    static BUTTONS: Cell<f32> = const { Cell::new(126.0) };
    static FULL: Cell<bool> = const { Cell::new(false) };
    static CURSOR: Cell<Option<PCWSTR>> = const { Cell::new(Some(IDC_ARROW)) };
}
static FROM_ENGINE: Mutex<VecDeque<Ev>> = Mutex::new(VecDeque::new());
const WM_ENGINE: u32 = WM_APP + 1;

fn id(h: HWND) -> isize { h.0 as isize }
fn hwnd(i: isize) -> HWND { HWND(i as _) }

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

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let me = id(h);
    let def = || DefWindowProcW(h, msg, wp, lp);
    let (main, over, list, config) = (MAIN.get() == me, OVERLAY.get() == me, LIST.get() == me, CONFIG.get() == me);
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 => {
            if main && IsZoomed(h).as_bool() && !FULL.get() { *(lp.0 as *mut RECT) = win::monitor(h).1 }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let k = GetDpiForWindow(h) as f32 / 96.0;
            let (r, (sx, sy)) = (win::window_rect(h), xy(lp));
            let (x, y, ww, hh) = ((sx - r.left) as f32 / k, (sy - r.top) as f32 / k, (r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k);
            if (main || list) && !IsZoomed(h).as_bool() && !FULL.get() {
                const M: f32 = 6.0;
                let (l, rr, t, b) = (x < M, x >= ww - M, y < if main { 4.0 } else { M }, y >= hh - M);
                let hit = match (l, rr, t, b) { (true, _, true, _) => HTTOPLEFT, (_, true, true, _) => HTTOPRIGHT, (true, _, _, true) => HTBOTTOMLEFT, (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT, (_, true, ..) => HTRIGHT, (_, _, true, _) => HTTOP, (.., true) => HTBOTTOM, _ => HTCLIENT };
                if hit != HTCLIENT { return LRESULT(hit as _) }
            }
            let (head, buttons) = if main { (if FULL.get() { 0.0 } else { TITLE }, BUTTONS.get()) } else if list { (34.0, 80.0) } else if config { (36.0, 46.0) } else { (0.0, 0.0) };
            return LRESULT(if y < head && x < ww - buttons { HTCAPTION } else { HTCLIENT } as _);
        }
        WM_GETMINMAXINFO if main || list => {
            let k = GetDpiForWindow(h) as f32 / 96.0;
            let m = &mut *(lp.0 as *mut MINMAXINFO);
            let (a, b) = if main { (680.0, 400.0) } else { (260.0, 200.0) };
            m.ptMinTrackSize = POINT { x: (a * k) as i32, y: (b * k) as i32 };
            return LRESULT(0);
        }
        // Mantiene encendidos Mica y el acrílico aunque la ventana no tenga el foco.
        WM_NCACTIVATE => return DefWindowProcW(h, msg, WPARAM(1), LPARAM(-1)),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => { let _ = ValidateRect(h, None); send(Ev::Paint(me)); return LRESULT(0) }
        WM_SETCURSOR if over && (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            SetCursor(CURSOR.get().map(|c| LoadCursorW(None, c).unwrap_or_default()).unwrap_or_default());
            return LRESULT(1);
        }
        // El teclado se queda en la ventana principal: ni los controles ni los menús toman el foco.
        WM_MOUSEACTIVATE if !(main || list || config) => return LRESULT(MA_NOACTIVATE as _),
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
    Nothing, Min, Max, Close, Update,
    Play, Stop, Prev, Next, Frame, List, Boosts, Loop, Sound, Info, Shot, Subs, Mute, Seek, Volume, Boost(usize),
    ListAdd, ListClose, ListRow(usize),
    Tab(usize), Row(usize, usize), Slide(usize, usize), Zero(usize, usize), Ext(usize), AllExt, Associate, Accept, Cancel,
}
impl Act { fn slider(self) -> bool { matches!(self, Act::Seek | Act::Volume | Act::Slide(..)) } }

pub struct Win { pub h: HWND, surf: Option<Surface>, pub hits: Vec<(R, Act)>, hover: Option<Act>, pressed: Option<Act>, scale: f32, dirty: bool, mouse: (f32, f32) }
impl Win {
    fn new(h: HWND) -> Win { Win { h, surf: None, hits: vec![], hover: None, pressed: None, scale: unsafe { GetDpiForWindow(h) } as f32 / 96.0, dirty: true, mouse: (0.0, 0.0) } }
    fn size(&self) -> (f32, f32) { let (a, b) = win::client(self.h); (a as f32 / self.scale, b as f32 / self.scale) }
    fn at(&self, x: f32, y: f32) -> Option<(R, Act)> { self.hits.iter().rev().find(|(r, _)| r.has(x, y)).copied() }
    fn paint(&mut self, g: &Gfx, f: impl FnOnce(&Gfx, f32, f32, Option<Act>) -> Vec<(R, Act)>) -> bool {
        self.dirty = false;
        let (pw, ph) = win::client(self.h);
        if pw <= 0 || ph <= 0 { return true }
        let size = (pw as u32, ph as u32);
        if self.surf.is_none() { self.surf = g.surface(self.h, size).ok(); }
        let Some(s) = self.surf.as_mut() else { return false };
        let (scale, hover) = (self.scale, self.hover);
        let mut hits = vec![];
        let ok = g.draw(s, size, scale, |g| hits = f(g, pw as f32 / scale, ph as f32 / scale, hover)).is_ok();
        self.hits = hits;
        ok
    }
}

#[derive(Clone)]
pub enum Cmd { None, Open, Toggle, Stop, Prev, Next, Chapter(usize), Track(String, String), LoadSub, Info, Full, Rotate, Config, Exit, Pick(usize, usize, String) }
#[derive(Clone)]
pub struct Item { pub label: String, key: &'static str, pub on: bool, checked: bool, line: bool, cmd: Cmd, pub sub: Vec<Item> }
fn item(label: &str, key: &'static str, on: bool, cmd: Cmd) -> Item { Item { label: label.into(), key, on, checked: false, line: false, cmd, sub: vec![] } }
fn line() -> Item { Item { line: true, on: false, ..item("", "", false, Cmd::None) } }
fn group(label: &str, sub: Vec<Item>) -> Item { Item { sub: sub.clone(), ..item(label, "", !sub.is_empty(), Cmd::None) } }

pub struct Popup { pub w: Win, pub items: Vec<Item>, sel: Option<usize>, scroll: f32, combo: bool }
impl Popup {
    fn height(i: &Item, combo: bool) -> f32 { if i.line { 5.0 } else if combo { 26.0 } else { 24.0 } }
    fn total(items: &[Item], combo: bool) -> f32 { items.iter().map(|i| Self::height(i, combo)).sum::<f32>() + if combo { 0.0 } else { 8.0 } }
    fn row(&self, n: usize) -> R {
        let y: f32 = self.items[..n].iter().map(|i| Self::height(i, self.combo)).sum();
        r(0.0, y + if self.combo { 0.0 } else { 4.0 } - self.scroll, self.w.size().0, Self::height(&self.items[n], self.combo))
    }
    fn find(&self, y: f32) -> Option<usize> { (0..self.items.len()).find(|n| { let a = self.row(*n); y >= a.y && y < a.y + a.h }).filter(|n| self.items[*n].on) }
}

// ---------------------------------------------------------------- configuración

type Get<T> = fn(&mut Settings) -> &mut T;
enum Row { Head(&'static str), Check(&'static str, Get<bool>), Pick(&'static str, Vec<&'static str>, Get<String>), Delay(Get<i32>), Folder, Update, Types, Associate, Note(&'static str) }

fn page(tab: usize) -> [Vec<Row>; 2] {
    use Row::*;
    match tab {
        0 => [vec![Head("Apariencia"), Pick("Fuente de la aplicación:", settings::FONTS.to_vec(), |s| &mut s.ui_font), Head("Configuración general"),
                Check("Siempre visible", |s| &mut s.on_top), Check("Iniciar la aplicación en pantalla completa", |s| &mut s.app_fullscreen), Head("Capturar fotograma"), Folder],
            vec![Head("Reproducir"), Check("Pasar solo al siguiente video", |s| &mut s.auto_next), Check("Reanudar donde quedó", |s| &mut s.resume),
                Check("Iniciar la reproducción en pantalla completa", |s| &mut s.play_fullscreen), Check("Búsqueda exacta (más lenta)", |s| &mut s.exact_seek),
                Pick("Paso para adelantar:", vec!["5 s", "10 s", "30 s"], |s| &mut s.step),
                Head("Actualizaciones"), Check("Actualizar al cerrar la aplicación", |s| &mut s.auto_update), Update]],
        1 => [vec![Head("Aceleración de hardware"), Pick("Decodificador:", player::DECODERS.iter().map(|d| d.0).collect(), |s| &mut s.decoder), Head("Desentrelazar"), Pick("Modo:", vec!["Auto", "Desactivar"], |s| &mut s.deinterlace)],
            vec![Head("Proyección"), Pick("Formato de imagen:", vec!["Original", "16:9", "4:3", "2.35:1"], |s| &mut s.aspect), Head("HDR"), Check("Llevar videos normales a HDR", |s| &mut s.auto_hdr)]],
        2 => [vec![Head("Configuración general"), Pick("Altavoces:", vec!["Automático", "Estéreo", "5.1", "7.1"], |s| &mut s.channels), Check("Enviar audio original por HDMI o S/PDIF", |s| &mut s.bitstream)],
            vec![Head("Sincronización de labios"), Delay(|s| &mut s.audio_delay)]],
        4 => [vec![Head("Videos que abrirá VibePlayer"), Types],
            vec![Head("Aplicación predeterminada"), Associate, Note("Windows pide que lo confirmes tú: el botón registra los formatos"),
                Note("marcados y abre su página. Allí pulsa «Establecer"), Note("predeterminado» o elige VibePlayer en cada formato."), Note("En rojo, los que ya se abren con VibePlayer.")]],
        _ => {
            let mut fonts = vec!["Agency FB"];
            fonts.extend(settings::FONTS.iter().filter(|f| !f.contains("WinUI")));
            fonts.extend(["Segoe UI", "Bahnschrift", "Arial", "Verdana"]);
            [vec![Head("Opciones de subtítulos"), Pick("Fuente:", fonts, |s| &mut s.sub_font), Pick("Tamaño de fuente:", vec!["Pequeño", "Normal", "Grande"], |s| &mut s.sub_size),
                Pick("Color de fuente:", vec!["Amarillo", "Blanco", "Celeste"], |s| &mut s.sub_color), Pick("Codificación:", vec!["Automática", "UTF-8", "Europa occidental"], |s| &mut s.sub_codepage),
                Check("Cargar subtítulos del mismo nombre", |s| &mut s.sub_auto)],
            vec![Head("Sincronización de los subtítulos"), Delay(|s| &mut s.sub_delay)]]
        }
    }
}
const BOOSTS: [(&str, Get<bool>); 5] = [("Movimiento más fluido", |s| &mut s.smooth), ("Realce de detalle", |s| &mut s.detail), ("Realce de luz", |s| &mut s.light), ("HDR automático", |s| &mut s.auto_hdr), ("Refuerzo de audio", |s| &mut s.audio_boost)];

pub struct Config { pub w: Win, pub tab: usize, old: Settings, focus: Option<Act> }
pub struct List { pub w: Win, scroll: f32, sel: Option<usize> }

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
    glass: [(HWND, R); 5],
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
    opts: Options,
    placed: RECT,
    pub update: Status,
    restart: bool,
    /// Cuándo llegaron los últimos archivos desde fuera.
    launched: std::time::Instant,
    /// Formatos que hoy se abren con VibePlayer.
    defaults: Vec<bool>,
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
        let (ww, hh) = (((settings.window_width.clamp(680.0, 16000.0) * k).round() as i32).min(work.right - work.left), ((settings.window_height.clamp(400.0, 16000.0) * k).round() as i32).min(work.bottom - work.top));
        let (x, y) = opts.at.unwrap_or((work.left + (work.right - work.left - ww) / 2, work.top + (work.bottom - work.top - hh) / 2));
        let a = RECT { left: x, top: y, right: x + ww, bottom: y + hh };
        let main = create(WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW, FRAME, MAIN_CLASS, "VibePlayer", a, HWND::default()).map_err(e)?;
        MAIN.set(id(main));
        win::decorate(main, Backdrop::Mica);
        let _ = SetWindowPos(main, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let stage = create(WINDOW_EX_STYLE(0), WS_CHILD | WS_CLIPCHILDREN | WINDOW_STYLE(4), w!("STATIC"), "", RECT { left: 0, top: 0, right: 10, bottom: 10 }, main).map_err(e)?;
        let mut glass = [(HWND::default(), R::default()); 5];
        for g in &mut glass { g.0 = create(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "", RECT::default(), main).map_err(e)?; win::decorate(g.0, Backdrop::Acrylic) }
        let over = create(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "Controles de VibePlayer", a, main).map_err(e)?;
        OVERLAY.set(id(over));
        win::decorate(over, Backdrop::None);
        DragAcceptFiles(over, true);
        DragAcceptFiles(main, true);

        let (volume, on_top, full, max) = (settings.volume, settings.on_top, settings.app_fullscreen, settings.maximized);
        let mut player = Player::new(settings);
        if !files.is_empty() { player.open(files) }
        let app = App { gfx, player, main: Win::new(main), over: Win::new(over), stage, glass, list: None, config: None, popups: vec![], panel: true, open: Open::None, info: None, osd: None,
            tip: None, tip_on: false, down: None, before: Default::default(), opts, placed: Default::default(), update: Status::Idle, restart: false, launched: std::time::Instant::now(), defaults: vec![] };
        APP.with(|c| *c.borrow_mut() = Some(app));
        send(Ev::Layout);
        let _ = ShowWindow(main, if opts.activate && max { SW_SHOWMAXIMIZED } else if opts.activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        let _ = ShowWindow(over, SW_SHOWNOACTIVATE);
        if on_top { with(|a| a.top(true)) }
        if full { with(|a| a.fullscreen()) }
        send(Ev::Layout);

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
            // Invisible significa que aún está arrancando o que ya se está cerrando: se espera.
            if let Some(h) = FindWindowW(MAIN_CLASS, None).ok().filter(|h| IsWindowVisible(*h).as_bool()) {
                let (mut pid, mut answer) = (0, 0);
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let d = COPYDATASTRUCT { dwData: LAUNCH, cbData: json.len() as u32, lpData: json.as_ptr() as _ };
                SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as _), SMTO_ABORTIFHUNG, 5000, Some(&mut answer));
                return answer == 1;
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
struct Areas { panel: R, seek: R, boosts: R, sound: R, info: R, osd: R }

impl App {
    fn areas(&self, w: f32, h: f32) -> Areas {
        let info = self.info.as_ref().map_or(0.0, |l| l.iter().map(|t| self.gfx.text_width(t, 13.0, false)).fold(120.0, f32::max) + 36.0);
        let osd = match &self.osd { Some(Notice::Text(t)) => (self.gfx.text_width(t, 16.0, false) + 40.0).max(132.0), _ => 132.0 };
        let clock = self.gfx.text_width("0:00:00 / 0:00:00", 12.0, false);
        Areas { panel: r(0.0, h - PANEL, w, PANEL), seek: r(10.0, h - PANEL, w - clock - 31.0, 30.0), boosts: r(((w - 300.0) / 2.0 - 165.0).max(8.0), h - 98.0 - 244.0, 300.0, 244.0),
            sound: r(w - 232.0, h - 146.0, 220.0, 48.0), info: r(w - 24.0 - info, 24.0, info, 164.0), osd: r(24.0, 24.0, osd, 64.0) }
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
                    if self.opts.activate { let _ = SetForegroundWindow(self.main.h); }
                }
                self.sync();
            }
            Ev::Focus(_) => self.refresh_defaults(),
            Ev::Update(s) => { self.update = s; self.main.dirty = true; if let Some(c) = &mut self.config { c.w.dirty = true } }
            Ev::Close(h) => {
                if self.config.as_ref().is_some_and(|c| id(c.w.h) == h) { self.close_config(false) }
                else if self.list.as_ref().is_some_and(|l| id(l.w.h) == h) { self.toggle_list() }
                else { self.quit() }
            }
            Ev::Leave(h) => {
                if let Some(w) = self.win(h) { if w.hover.take().is_some() { w.dirty = true } }
                if h == id(self.over.h) { self.tip = None; self.tip_on = false; if !self.busy() { self.hide_panel() } }
            }
            Ev::Wheel(_, d) => {
                if let Some(p) = self.popups.last_mut() {
                    let max = (Popup::total(&p.items, p.combo) - p.w.size().1).max(0.0);
                    p.scroll = (p.scroll - d * 60.0).clamp(0.0, max); p.w.dirty = true;
                } else if self.config.is_some() {}
                else if let Some(l) = self.list.as_mut().filter(|l| under(l.w.h)) {
                    let max = (self.player.items.len() as f32 * 36.0 - (l.w.size().1 - 34.0)).max(0.0);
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
            if String::from_utf16_lossy(&b[..n]) != text { let _ = SetWindowTextW(self.main.h, &HSTRING::from(text)); self.main.dirty = true; if let Some(l) = &mut self.list { l.w.dirty = true } }
            // Sin video se oculta la superficie negra para que se vea Mica.
            if IsWindowVisible(self.stage).as_bool() != self.player.loaded { let _ = ShowWindow(self.stage, if self.player.loaded { SW_SHOWNA } else { SW_HIDE }); self.over.dirty = true; self.main.dirty = true }
        }
        if !self.player.loaded { self.panel = true; if self.info.take().is_some() { self.stop(T_INFO) } CURSOR.set(Some(IDC_ARROW)); }
        if let Some(l) = &mut self.list { if l.sel != self.player.index { l.sel = self.player.index; l.w.dirty = true } }
        if let Some(n) = self.player.notice.take() { self.osd = Some(n); self.after(T_OSD, 1200); self.over.dirty = true }
        self.over.dirty |= self.panel;
    }

    fn after(&self, t: usize, ms: u32) { unsafe { SetTimer(self.main.h, t, ms, None); } }
    fn stop(&self, t: usize) { unsafe { let _ = KillTimer(self.main.h, t); } }

    fn timer(&mut self, t: usize) {
        match t {
            T_HIDE => { let over_panel = self.over.hover.is_some(); if !over_panel && !self.busy() { self.hide_panel() } }
            T_OSD => { self.stop(t); self.osd = None; self.over.dirty = true }
            T_INFO => if self.info.is_some() { self.info = Some(self.player.details()); self.over.dirty = true },
            T_TIP => { self.stop(t); self.tip_on = self.tip.is_some(); self.over.dirty = true }
            _ => {}
        }
    }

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
            let title = if FULL.get() { 0 } else { (TITLE * self.main.scale).round() as i32 };
            let (cw, ch) = win::client(self.main.h);
            let mut o = POINT { x: 0, y: title };
            let _ = ClientToScreen(self.main.h, &mut o);
            let a = RECT { left: o.x, top: o.y, right: o.x + cw, bottom: o.y + (ch - title).max(1) };
            if a == self.placed { return }
            let resized = (a.right - a.left, a.bottom - a.top) != (self.placed.right - self.placed.left, self.placed.bottom - self.placed.top);
            self.placed = a;
            if resized { let _ = SetWindowPos(self.stage, None, 0, title, cw, (ch - title).max(1), SWP_NOZORDER | SWP_NOACTIVATE); }
            let _ = SetWindowPos(self.over.h, None, a.left, a.top, cw, a.bottom - a.top, SWP_NOZORDER | SWP_NOACTIVATE);
            for g in &mut self.glass { g.1 = r(-1.0, 0.0, 0.0, 0.0) }
            self.main.dirty |= resized;
            if resized { self.over.dirty = true } else { self.place_glass() }
        }
    }

    /// Una superficie acrílica detrás de cada panel, entre el video y los controles.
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
        }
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
            Act::Min => unsafe { let _ = ShowWindow(self.main.h, SW_MINIMIZE); }, Act::Max => self.maximize(), Act::Close => self.quit(),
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
            Act::Nothing | Act::Seek | Act::Volume | Act::Slide(..) => {}
        }
        self.over.dirty = true;
        self.sync();
    }

    fn run(&mut self, c: Cmd) {
        match c {
            Cmd::None => {}
            Cmd::Open => self.ask(Ask::Open), Cmd::Toggle => self.player.toggle(), Cmd::Stop => self.player.stop(), Cmd::Prev => self.player.previous(), Cmd::Next => self.player.next(),
            Cmd::Chapter(i) => self.player.chapter(i), Cmd::Track(k, i) => self.player.select(&k, &i), Cmd::LoadSub => self.ask(Ask::Subtitle),
            Cmd::Info => self.toggle_info(), Cmd::Full => self.fullscreen(), Cmd::Rotate => self.player.rotate(), Cmd::Config => self.open_config(), Cmd::Exit => { self.quit(); return }
            Cmd::Pick(c, i, v) => { let tab = self.config.as_ref().map_or(0, |c| c.tab); if let Row::Pick(_, _, get) = page(tab)[c][i] { self.edit(|s| *get(s) = v) } }
        }
        self.sync();
    }

    fn ask(&mut self, what: Ask) {
        let owner = match what { Ask::Folder => self.config.as_ref().map(|c| c.w.h), Ask::Add => self.list.as_ref().map(|l| l.w.h), _ => None }.unwrap_or(self.main.h);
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
        self.main.dirty = true;
        self.layout();
        self.show_panel();
    }

    pub fn main_dirty(&mut self) { self.main.dirty = true }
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
        let s = &mut self.player.settings;
        (s.window_width, s.window_height) = ((r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k);
        s.maximized = p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || (p.showCmd == SW_SHOWMINIMIZED.0 as u32 && p.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0);
    }
    fn update_text(&self) -> String {
        let v = update::version();
        match &self.update {
            Status::Idle => format!("Versión {v} · Buscar ahora"), Status::Checking => format!("Versión {v} · Buscando…"), Status::Latest => format!("Versión {v} · Estás al día"),
            Status::Failed => format!("Versión {v} · No se pudo comprobar. Reintentar"), Status::Ready(n, _) => format!("Reiniciar y actualizar a {n}"), Status::Available(n) => format!("Descargar la versión {n}"),
        }
    }

    pub fn quit(&mut self) {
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
            (_, VK_SPACE) => self.player.toggle(), (_, VK_S) => self.player.stop(), (_, VK_PRIOR) => self.player.previous(), (_, VK_NEXT) => self.player.next(),
            (_, VK_LEFT) => self.player.seek(-step), (_, VK_RIGHT) => self.player.seek(step),
            (_, VK_UP) => self.step_volume(5.0), (_, VK_DOWN) => self.step_volume(-5.0),
            (_, VK_OEM_PERIOD) => self.player.frame(), (_, VK_RETURN) | (_, VK_F) => self.fullscreen(),
            (_, VK_ESCAPE) => if FULL.get() { self.fullscreen() },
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
                if !is_over { return }
                if moved { self.show_panel(); self.hint(hit) }
                if self.down.is_none() {
                    CURSOR.set(Some(match self.edge(x, y) { HTLEFT | HTRIGHT => IDC_SIZEWE, HTBOTTOM => IDC_SIZENS, HTBOTTOMLEFT => IDC_SIZENESW, HTBOTTOMRIGHT => IDC_SIZENWSE, _ => IDC_ARROW }));
                } else if let Some((dx, dy)) = self.down.filter(|_| !FULL.get()) {
                    if (x - dx).abs() + (y - dy).abs() > 5.0 { self.down = None; self.native(HTCAPTION) }
                }
            }
            Mouse::Down | Mouse::Double => {
                if is_over {
                    unsafe { if GetForegroundWindow() != self.main.h && self.opts.activate { let _ = SetForegroundWindow(self.main.h); } }
                    let e = self.edge(x, y);
                    if e != 0 { return self.native(e) }
                }
                if let Some((a, act)) = hit {
                    if m == Mouse::Double && is_list { if let Act::ListRow(i) = act { self.player.go(i); return self.sync() } }
                    let w = self.win(h).unwrap();
                    w.pressed = Some(act);
                    unsafe { SetCapture(w.h); }
                    if act.slider() { self.slide(act, a, x, true) }
                } else if is_over {
                    if self.open != Open::None { self.open = Open::None; self.over.dirty = true; return }
                    if m == Mouse::Double { self.down = None; return self.fullscreen() }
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
                unsafe { if self.opts.activate { let _ = SetForegroundWindow(self.main.h); } }
                self.menu(Some((x, y)))
            },
        }
    }

    fn edge(&self, x: f32, y: f32) -> u32 {
        if FULL.get() || unsafe { IsZoomed(self.main.h).as_bool() } { return 0 }
        const M: f32 = 6.0;
        let (w, h) = self.over.size();
        match (x < M, x > w - M, y > h - M) { (true, _, true) => HTBOTTOMLEFT, (_, true, true) => HTBOTTOMRIGHT, (_, _, true) => HTBOTTOM, (true, ..) => HTLEFT, (_, true, _) => HTRIGHT, _ => 0 }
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
        let items = vec![item("Abrir…", "Ctrl+O", true, Cmd::Open), line(),
            item(if on && !p.paused { "Pausa" } else { "Reproducir" }, "Espacio", on || !p.items.is_empty(), Cmd::Toggle), item("Detener", "S", on, Cmd::Stop),
            item("Anterior", "Re Pág", p.index.is_some_and(|i| i > 0), Cmd::Prev), item("Siguiente", "Av Pág", p.has_next(), Cmd::Next),
            group("Capítulo", chapters.iter().enumerate().map(|(i, c)| item(c, "", true, Cmd::Chapter(i))).collect()), line(),
            group("Pista de audio", of("audio")), group("Subtítulos", subs), group("Pista de vídeo", of("video")), line(),
            item("Información", "I", on, Cmd::Info), Item { checked: FULL.get(), ..item("Pantalla completa", "Entrar", true, Cmd::Full) }, item("Rotar", "R", on, Cmd::Rotate), item("Configuración", "Ctrl+S", true, Cmd::Config), line(),
            item("Salir", "Alt+F4", true, Cmd::Exit)];
        let (x, y) = at.unwrap_or((40.0, 40.0));
        let k = self.over.scale;
        self.popup(items, self.placed.left + (x * k) as i32, self.placed.top + (y * k) as i32, 200.0, false);
    }

    fn popup(&mut self, items: Vec<Item>, x: i32, y: i32, width: f32, combo: bool) {
        let owner = self.config.as_ref().map_or(self.over.h, |c| c.w.h);
        let k = self.over.scale;
        let width = if combo { width } else { items.iter().map(|i| self.gfx.text_width(&i.label, 12.0, false) + self.gfx.text_width(i.key, 11.0, false) + 62.0).fold(width, f32::max).min(520.0) };
        let height = Popup::total(&items, combo).min(if combo { 260.0 } else { 640.0 });
        let work = win::monitor(self.main.h).1;
        let (pw, ph) = ((width * k) as i32, (height * k) as i32);
        let (x, y) = (x.min(work.right - pw).max(work.left), y.min(work.bottom - ph).max(work.top));
        let Ok(h) = create(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP, WS_POPUP, CLASS, "Menú", RECT { left: x, top: y, right: x + pw, bottom: y + ph }, owner) else { return };
        win::decorate(h, Backdrop::Acrylic);
        let mut w = Win::new(h);
        w.scale = k;
        self.popups.push(Popup { w, items, sel: None, scroll: 0.0, combo });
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
        if !sub.is_empty() { self.popup(sub, wr.right - 2, wr.top + ((a.y - 4.0) * p.w.scale) as i32, 150.0, false) }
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
    fn child(&self, title: &str, style: WINDOW_STYLE, x: i32, y: i32, w: f32, h: f32) -> Option<HWND> {
        let k = self.main.scale;
        let h = create(WS_EX_NOREDIRECTIONBITMAP, style, CLASS, title, RECT { left: x, top: y, right: x + (w * k) as i32, bottom: y + (h * k) as i32 }, self.main.h).ok()?;
        win::decorate(h, Backdrop::Mica);
        Some(h)
    }
    pub fn toggle_list(&mut self) {
        if let Some(l) = self.list.take() { LIST.set(0); let h = l.w.h; drop(l); unsafe { let _ = DestroyWindow(h); } self.over.dirty = true; return }
        let (r, k, work) = (win::window_rect(self.main.h), self.main.scale, win::monitor(self.main.h).1);
        let x = (r.right + 10).min(work.right - (360.0 * k) as i32);
        let Some(h) = self.child("Lista de reproducción", WS_POPUP | WS_THICKFRAME, x, r.top, 360.0, 480.0) else { return };
        LIST.set(id(h));
        unsafe { let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); DragAcceptFiles(h, true); }
        self.list = Some(List { w: Win::new(h), scroll: 0.0, sel: self.player.index });
        self.redraw();
        unsafe { let _ = ShowWindow(h, SW_SHOWNOACTIVATE); }
        self.over.dirty = true;
    }

    pub fn open_config(&mut self) {
        if self.config.is_some() { return }
        let (r, k) = (win::window_rect(self.main.h), self.main.scale);
        let (x, y) = ((r.left + r.right - (838.0 * k) as i32) / 2, (r.top + r.bottom - (518.0 * k) as i32) / 2);
        let Some(h) = self.child("Configuración de VibePlayer", WS_POPUP, x, y.max(win::monitor(self.main.h).1.top), 838.0, 518.0) else { return };
        CONFIG.set(id(h));
        self.config = Some(Config { w: Win::new(h), tab: 0, old: self.player.settings.clone(), focus: None });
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
        unsafe { if self.opts.activate { let _ = SetForegroundWindow(self.main.h); } let _ = DestroyWindow(h); }
    }
    /// Cambia los ajustes y los aplica al momento.
    pub fn edit(&mut self, f: impl FnOnce(&mut Settings)) {
        let top = self.player.settings.on_top;
        f(&mut self.player.settings);
        let s = &self.player.settings;
        if s.on_top != top { self.top(s.on_top) }
        self.gfx.set_font(&s.ui_font);
        self.player.apply();
        self.main.dirty = true;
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
                self.popup(items, wr.left + (a.x * k) as i32, wr.top + ((a.y + a.h) * k) as i32, a.w, true);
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
        if self.main.dirty { let blank = Win::new(self.main.h); let mut w = std::mem::replace(&mut self.main, blank); ok &= w.paint(&self.gfx, |g, ww, _, h| self.draw_title(g, ww, h)); self.main = w }
        if self.over.dirty {
            self.place_glass();
            let blank = Win::new(self.over.h);
            let mut w = std::mem::replace(&mut self.over, blank);
            let mouse = w.mouse;
            ok &= w.paint(&self.gfx, |g, ww, hh, h| self.draw_over(g, ww, hh, h, mouse));
            self.over = w;
        }
        if let Some(mut l) = self.list.take_if(|l| l.w.dirty) { let (scroll, sel) = (l.scroll, l.sel); ok &= l.w.paint(&self.gfx, |g, w, h, o| self.draw_list(g, w, h, o, scroll, sel)); self.list = Some(l) }
        if let Some(mut c) = self.config.take_if(|c| c.w.dirty) {
            let mut s = self.player.settings.clone();
            let (tab, focus, update) = (c.tab, c.focus, self.update_text());
            ok &= c.w.paint(&self.gfx, |g, w, h, o| draw_config(g, w, h, o, tab, focus, &mut s, &update, &self.defaults));
            self.config = Some(c);
        }
        for i in 0..self.popups.len() {
            if !self.popups[i].w.dirty { continue }
            let mut p = self.popups.remove(i);
            let blank = Win::new(p.w.h);
            let mut w = std::mem::replace(&mut p.w, blank);
            ok &= w.paint(&self.gfx, |g, ww, hh, _| draw_popup(g, ww, hh, &p, w_scale_rows(&p, ww)));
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

    fn draw_title(&self, g: &Gfx, w: f32, hover: Option<Act>) -> Vec<(R, Act)> {
        if FULL.get() { return vec![] }
        g.icon(LOGO, r(11.0, 7.5, 13.0, 13.0), 24.0, Paint::Fill, ACCENT);
        let news = match &self.update { Status::Ready(v, _) => format!("Actualizar a {v}"), Status::Available(v) => format!("Descargar {v}"), _ => String::new() };
        let extra = if news.is_empty() { 0.0 } else { g.text_width(&news, 11.0, true) + 24.0 };
        BUTTONS.set(126.0 + extra);
        g.text(self.player.name().as_deref().unwrap_or("VibePlayer"), r(31.0, 0.0, w - 31.0 - 138.0 - extra, TITLE), 12.0, false, Align::Left, SOFT);
        let mut hits = vec![];
        if extra > 0.0 {
            let b = r(w - 126.0 - extra, 0.0, extra, TITLE);
            if hover == Some(Act::Update) { g.rect(b, 0x22FFFFFF) }
            g.text(&news, b, 11.0, true, Align::Center, HEAD);
            hits.push((b, Act::Update));
        }
        for (i, (d, a)) in [("M4 11H18", Act::Min), ("M4 4H18V18H4Z", Act::Max), (CROSS, Act::Close)].into_iter().enumerate() {
            let b = r(w - 126.0 + 42.0 * i as f32, 0.0, 42.0, TITLE);
            if hover == Some(a) { g.rect(b, if a == Act::Close { 0xCCE5265B } else { 0x22FFFFFF }) }
            g.icon(d, r(b.x + 15.5, 8.5, 11.0, 11.0), 22.0, Paint::Stroke(1.9), SOFT);
            hits.push((b, a));
        }
        hits
    }

    fn draw_over(&self, g: &Gfx, w: f32, h: f32, hover: Option<Act>, mouse: (f32, f32)) -> Vec<(R, Act)> {
        let (p, a) = (&self.player, self.areas(w, h));
        let mut hits = vec![];
        if !p.loaded {
            g.idle_art(r(0.0, 0.0, w, h));
            let y = (h - 58.0 - 205.0) / 2.0;
            let logo = r(w / 2.0 - 78.0, y - 12.0, 156.0, 156.0);
            g.icon(LOGO, logo, 24.0, Paint::Fill, ACCENT);
            g.icon(LOGO, logo, 24.0, Paint::Stroke(2.4), ACCENT);
            g.text("VibePlayer", r(0.0, y + 146.0, w, 40.0), 30.0, true, Align::Center, INK);
            g.text("Suelta un video aquí o pulsa Ctrl+O", r(0.0, y + 186.0, w, 20.0), 14.0, false, Align::Center, 0xFFE8EDF1);
        }
        if let Some(n) = &self.osd {
            g.rect(a.osd, GLASS);
            let c = (a.osd.x + a.osd.w / 2.0, a.osd.y + a.osd.h / 2.0);
            let shape = match n { Notice::Play => PLAY, Notice::Pause => PAUSE, Notice::Shot => SHOT, Notice::Text(_) => "" };
            if let Notice::Text(t) = n { g.text(t, a.osd, 16.0, false, Align::Center, INK) } else {
                g.circle(c.0, c.1, 23.0, Paint::Stroke(2.0), TAB);
                g.icon(shape, r(c.0 - 12.0, c.1 - 12.0, 24.0, 24.0), 28.0, Paint::Fill, 0xFFFFFFFF);
            }
        }
        if let Some(l) = &self.info {
            g.rect(a.info, GLASS);
            g.text("Información", r(a.info.x + 18.0, a.info.y + 12.0, 200.0, 22.0), 13.0, true, Align::Left, INK);
            for (i, t) in l.iter().enumerate() { g.text(t, r(a.info.x + 18.0, a.info.y + 40.0 + 22.0 * i as f32, a.info.w - 20.0, 22.0), 13.0, false, Align::Left, INK) }
        }
        if !self.panel { return hits }

        g.rect(a.panel, GLASS);
        g.rect(r(0.0, a.panel.y, w, 30.0), 0x40000000);
        hits.push((a.panel, Act::Nothing));
        bar(g, a.seek, p.time / p.duration.max(0.001), hover == Some(Act::Seek));
        g.text(&format!("{} / {}", clock(p.time), clock(p.duration)), r(a.seek.x + a.seek.w, a.seek.y, w - a.seek.x - a.seek.w - 11.0, 30.0), 12.0, false, Align::Right, SOFT);
        if p.loaded { hits.push((a.seek, Act::Seek)) }

        let y = a.panel.y + 35.0;
        let mut button = |x: f32, act: Act, d: &'static str, solid: bool, c: u32| {
            let b = r(x, y, 48.0, 48.0);
            if hover == Some(act) { g.rect(b, 0x22FFFFFF) }
            g.icon(d, r(x + 14.0, y + 14.0, 20.0, 20.0), 22.0, if solid { Paint::Fill } else { Paint::Stroke(1.9) }, c);
            hits.push((b, act));
        };
        let lit = |on: bool, c: u32| if on { ACCENT } else { c };
        if p.loaded {
            button(8.0, Act::Info, "M11 1A10 10 0 1 0 11 21A10 10 0 1 0 11 1ZM9.5 5H12.5V7.5H9.5ZM9.5 9.5H12.5V17H9.5Z", true, lit(self.info.is_some(), DIM));
            button(56.0, Act::Shot, "M2 5H7L8.5 3H13.5L15 5H20V18H2ZM11 7A4.5 4.5 0 1 0 11 16A4.5 4.5 0 1 0 11 7ZM11 9A2.5 2.5 0 1 1 11 14A2.5 2.5 0 1 1 11 9Z", true, DIM);
            button(104.0, Act::Subs, "M2 4H20V15H15V19L10 15H2Z", true, lit(p.subs, DIM));
        }
        let x = w / 2.0 - 170.0;
        button(x, Act::Boosts, "M2 6H20M2 11H20M2 16H20M7 4V8M15 9V13M9 14V18", false, lit(self.open == Open::Boosts, SOFT));
        button(x + 48.0, Act::Stop, "M4 4H18V18H4Z", true, SOFT);
        button(x + 96.0, Act::Prev, "M3 4H6V18H3ZM19 4V18L7 11Z", true, SOFT);
        button(x + 196.0, Act::Next, "M16 4H19V18H16ZM3 4V18L15 11Z", true, SOFT);
        button(x + 244.0, Act::Frame, "M3 4H6V18H3ZM9 4V18L20 11Z", true, SOFT);
        button(x + 292.0, Act::List, "M3 5H3.01M8 5H19M3 11H3.01M8 11H19M3 17H3.01M8 17H19", false, lit(self.list.is_some(), SOFT));
        button(w - 104.0, Act::Loop, "M17 7A7.5 7.5 0 1 0 18.5 12M18 3V8H13", false, lit(p.looping, DIM));
        button(w - 56.0, Act::Sound, "M3 8H6L11 4V18L6 14H3ZM14.5 8C16 9.5 16 12.5 14.5 14M17 5.5C20 8.5 20 13.5 17 16.5", false, lit(p.muted || self.open == Open::Sound, DIM));
        let (cx, cy, on) = (x + 170.0, y + 24.0, hover == Some(Act::Play));
        if on { g.circle(cx, cy, 23.5, Paint::Fill, 0x33FFFFFF) }
        g.circle(cx, cy, 22.5, Paint::Stroke(2.0), if on { 0xFF9AAAB6 } else { 0xFF526270 });
        g.icon(if p.loaded && !p.paused { PAUSE } else { PLAY }, r(cx - 14.0, cy - 14.0, 28.0, 28.0), 28.0, Paint::Fill, 0xFFFFFFFF);
        hits.push((r(cx - 26.0, y, 52.0, 48.0), Act::Play));

        if self.open == Open::Boosts {
            let b = a.boosts;
            g.rect(b, GLASS);
            hits.push((b, Act::Nothing));
            g.text("Mejoras de imagen y sonido", r(b.x + 18.0, b.y + 14.0, b.w, 22.0), 13.0, true, Align::Left, INK);
            let mut s = p.settings.clone();
            for (i, (t, get)) in BOOSTS.iter().enumerate() {
                let row = r(b.x + 18.0, b.y + 42.0 + 38.0 * i as f32, b.w - 36.0, 38.0);
                check(g, row, t, *get(&mut s), hover == Some(Act::Boost(i)), false);
                hits.push((row, Act::Boost(i)));
            }
        }
        if self.open == Open::Sound {
            let b = a.sound;
            g.rect(b, GLASS);
            hits.push((b, Act::Nothing));
            let m = r(b.x, b.y, 44.0, 48.0);
            if hover == Some(Act::Mute) { g.rect(m, 0x22FFFFFF) }
            g.icon("M3 8H6L11 4V18L6 14H3ZM15 8.5L19 13.5M19 8.5L15 13.5", r(m.x + 12.0, m.y + 14.0, 20.0, 20.0), 22.0, Paint::Stroke(1.9), lit(p.muted, SOFT));
            let v = if p.muted { 0.0 } else { p.volume };
            let s = r(b.x + 44.0, b.y, 138.0, 48.0);
            bar(g, s, v / 100.0, hover == Some(Act::Volume));
            g.text(&format!("{v:.0}"), r(b.x + 182.0, b.y, 38.0, 48.0), 13.0, false, Align::Center, INK);
            hits.push((m, Act::Mute));
            hits.push((s, Act::Volume));
        }
        // Avisos: el momento del video bajo el cursor o el nombre del botón.
        let seek = p.loaded && hover == Some(Act::Seek);
        let label = if seek { clock(((mouse.0 - a.seek.x) / a.seek.w).clamp(0.0, 1.0) as f64 * p.duration) } else { self.tip.filter(|_| self.tip_on).map_or("", |t| tip(t.0)).into() };
        if !label.is_empty() {
            let tw = g.text_width(&label, 12.0, false) + 18.0;
            let mid = if seek { mouse.0 } else { self.tip.map_or(0.0, |t| t.1.x + t.1.w / 2.0) };
            let b = r((mid - tw / 2.0).clamp(4.0, (w - tw - 4.0).max(4.0)), a.panel.y - 32.0, tw, 26.0);
            g.rect(b, 0xE61B242D);
            g.text(&label, b, 12.0, false, Align::Center, INK);
        }
        hits
    }

    fn draw_list(&self, g: &Gfx, w: f32, h: f32, hover: Option<Act>, scroll: f32, sel: Option<usize>) -> Vec<(R, Act)> {
        let mut hits = vec![];
        g.clip(r(0.0, 34.0, w, h - 34.0), || for (i, f) in self.player.items.iter().enumerate() {
            let row = r(0.0, 34.0 + 36.0 * i as f32 - scroll, w, 36.0);
            if row.y + row.h < 34.0 || row.y > h { continue }
            if sel == Some(i) { g.rect(row, 0x26FFFFFF) } else if hover == Some(Act::ListRow(i)) { g.rect(row, 0x14FFFFFF) }
            g.text(&player::display(f), r(15.0, row.y, w - 30.0, row.h), 13.0, false, Align::Left, if self.player.index == Some(i) { ACCENT } else { INK });
            hits.push((row, Act::ListRow(i)));
        });
        g.text("Lista de reproducción", r(15.0, 0.0, w - 100.0, 34.0), 12.0, false, Align::Left, INK);
        hits.push((r(0.0, 0.0, w, 34.0), Act::Nothing));
        for (i, (d, a)) in [(PLUS, Act::ListAdd), (CROSS, Act::ListClose)].into_iter().enumerate() {
            let b = r(w - 80.0 + 40.0 * i as f32, 0.0, 40.0, 34.0);
            if hover == Some(a) { g.rect(b, 0x22FFFFFF) }
            g.icon(d, r(b.x + 14.0, 11.0, 12.0, 12.0), 22.0, Paint::Stroke(1.9), SOFT);
            hits.push((b, a));
        }
        hits
    }
}

fn under(h: HWND) -> bool {
    let mut p = POINT::default();
    unsafe { let _ = GetCursorPos(&mut p); WindowFromPoint(p) == h }
}

fn tip(a: Act) -> &'static str {
    match a {
        Act::Info => "Información (I)", Act::Shot => "Capturar fotograma (C)", Act::Subs => "Mostrar subtítulos (V)", Act::Boosts => "Mejoras de imagen y sonido", Act::Stop => "Detener (S)",
        Act::Prev => "Anterior (Re Pág)", Act::Play => "Reproducir/Pausa (Espacio)", Act::Next => "Siguiente (Av Pág)", Act::Frame => "Avanzar un fotograma (.)", Act::List => "Lista de reproducción (L)",
        Act::Loop => "Repetir", Act::Sound => "Volumen (flechas arriba y abajo)", _ => "",
    }
}

fn bar(g: &Gfx, a: R, t: f64, active: bool) {
    let (y, x) = (a.y + a.h / 2.0, t.clamp(0.0, 1.0) as f32 * a.w);
    g.rect(r(a.x, y - 1.5, a.w, 3.0), 0xFF05080B);
    g.rect(r(a.x, y - 1.5, x, 3.0), ACCENT);
    if active { g.circle(a.x + x, y, 5.5, Paint::Fill, 0xFFFFFFFF) }
}

fn check(g: &Gfx, a: R, label: &str, on: bool, hover: bool, focus: bool) {
    let b = r(a.x, a.y + (a.h - 24.0) / 2.0, 24.0, 24.0);
    g.rect(b, 0x40000000);
    g.frame(b, 2.0, if focus { ACCENT } else if hover { 0x99FFFFFF } else { 0x5CFFFFFF });
    if on { g.rect(b.inset(5.0), ACCENT) }
    g.text(label, r(a.x + 42.0, a.y, a.w - 42.0, a.h), 13.0, false, Align::Left, INK);
}

fn w_scale_rows(p: &Popup, w: f32) -> Vec<R> {
    let mut y = if p.combo { 0.0 } else { 4.0 } - p.scroll;
    p.items.iter().map(|i| { let h = Popup::height(i, p.combo); let a = r(0.0, y, w, h); y += h; a }).collect()
}
fn draw_popup(g: &Gfx, w: f32, h: f32, p: &Popup, rows: Vec<R>) -> Vec<(R, Act)> {
    g.rect(r(0.0, 0.0, w, h), 0x73202A33);
    for (i, (it, a)) in p.items.iter().zip(rows).enumerate() {
        if a.y + a.h < 0.0 || a.y > h { continue }
        if it.line { g.rect(r(8.0, a.y + 2.0, w - 16.0, 1.0), 0x2EFFFFFF); continue }
        if p.sel == Some(i) { g.rect(a, if p.combo { TAB } else { 0x26FFFFFF }) }
        let x = if p.combo { 13.0 } else { 26.0 };
        if it.checked { if p.combo { if p.sel != Some(i) { g.rect(r(0.0, a.y, 3.0, a.h), ACCENT) } } else { g.circle(13.5, a.y + a.h / 2.0, 3.0, Paint::Fill, ACCENT) } }
        g.text(&it.label, r(x, a.y, w - x - 20.0, a.h), 12.0, false, Align::Left, if it.on { INK } else { 0xFF7F8E99 });
        if !it.sub.is_empty() { g.icon("M8 5L14 11L8 17", r(w - 22.0, a.y + 7.0, 10.0, 10.0), 22.0, Paint::Stroke(2.0), 0xFF9FADB8) }
        else { g.text(it.key, r(0.0, a.y, w - 13.0, a.h), 11.0, false, Align::Right, 0xFF9FADB8) }
    }
    g.frame(r(0.0, 0.0, w, h), 1.0, 0x40FFFFFF);
    vec![]
}

fn draw_config(g: &Gfx, w: f32, h: f32, hover: Option<Act>, tab: usize, focus: Option<Act>, s: &mut Settings, update: &str, defaults: &[bool]) -> Vec<(R, Act)> {
    let mut hits = vec![];
    let ring = |a: R, act: Act| if focus == Some(act) { g.frame(a, 1.0, ACCENT) };
    g.text("Configuración", r(14.0, 0.0, 300.0, 36.0), 13.0, false, Align::Left, 0xFFA5B1BA);
    g.rect(r(10.0, 36.0, w - 20.0, 92.0), 0x26000000);
    for (i, (name, icon)) in TABS.into_iter().enumerate() {
        let b = r(15.0 + 101.0 * i as f32, 58.0, 97.0, 65.0);
        g.rect(b, if i == tab { TAB } else if hover == Some(Act::Tab(i)) { 0x3DFFFFFF } else { 0x1FFFFFFF });
        g.icon(icon, r(b.x + 7.0, b.y + 6.0, 25.0, 25.0), 24.0, Paint::Fill, 0xFFFFFFFF);
        g.text(name, r(b.x + 7.0, b.y + 40.0, 88.0, 20.0), 13.0, false, Align::Left, INK);
        ring(b, Act::Tab(i));
        hits.push((b, Act::Tab(i)));
    }
    let body = r(10.0, 136.0, w - 20.0, h - 136.0 - 52.0);
    g.rect(body, 0x33000000);
    let col = body.w / 2.0;
    for (c, rows) in page(tab).into_iter().enumerate() {
        let (x, cw) = (body.x + col * c as f32 + 10.0, col - 20.0);
        let mut y = body.y + 5.0;
        for (i, row) in rows.into_iter().enumerate() {
            let act = Act::Row(c, i);
            let (on, foc) = (hover == Some(act), focus == Some(act));
            match row {
                Row::Head(t) => { g.text(t, r(x + 10.0, y + 4.0, cw, 22.0), 13.0, false, Align::Left, HEAD); g.rect(r(x, y + 29.0, cw, 1.0), 0x24FFFFFF); y += 36.0 }
                Row::Check(t, get) => { let a = r(x + 10.0, y, cw - 10.0, 33.0); check(g, a, t, *get(s), on, foc); hits.push((a, act)); y += 33.0 }
                Row::Pick(t, _, get) => {
                    g.text(t, r(x + 10.0, y, cw - 200.0, 34.0), 13.0, false, Align::Left, INK);
                    let a = r(x + cw - 190.0, y + 1.5, 190.0, 31.0);
                    g.rect(a, if on { 0x33FFFFFF } else { 0x1FFFFFFF });
                    g.text(get(s), r(a.x + 13.0, a.y, a.w - 43.0, a.h), 13.0, false, Align::Left, INK);
                    g.icon("M0 0L6 6L12 0", r(a.x + a.w - 24.0, a.y + 12.0, 12.0, 12.0), 12.0, Paint::Stroke(1.4), 0xFFDBE1E5);
                    ring(a, act);
                    hits.push((a, act));
                    y += 34.0;
                }
                Row::Delay(get) => {
                    let v = *get(s);
                    let a = r(x + 10.0, y, cw - 86.0, 34.0);
                    bar(g, a, (v + 2000) as f64 / 4000.0, matches!(hover, Some(Act::Slide(..))) || focus == Some(Act::Slide(c, i)));
                    g.text(&format!("{v} ms"), r(x + cw - 76.0, y, 66.0, 34.0), 13.0, false, Align::Right, HEAD);
                    hits.push((a, Act::Slide(c, i)));
                    let z = r(x + 10.0, y + 42.0, 98.0, 32.0);
                    flat(g, z, "Restablecer", hover == Some(Act::Zero(c, i)));
                    ring(z, Act::Zero(c, i));
                    hits.push((z, Act::Zero(c, i)));
                    y += 80.0;
                }
                Row::Types => {
                    for (n, e) in player::VIDEO.iter().enumerate() {
                        let a = r(x + 10.0 + (n % 3) as f32 * 122.0, y + (n / 3) as f32 * 33.0, 118.0, 33.0);
                        let name = e.to_uppercase();
                        check(g, a, "", s.video_types.iter().any(|t| t == e), hover == Some(Act::Ext(n)), focus == Some(Act::Ext(n)));
                        g.text(&name, r(a.x + 34.0, a.y, a.w - 34.0, a.h), 13.0, false, Align::Left, if defaults.get(n) == Some(&true) { HEAD } else { INK });
                        hits.push((a, Act::Ext(n)));
                    }
                    y += player::VIDEO.len().div_ceil(3) as f32 * 33.0 + 8.0;
                    let a = r(x + 10.0, y, 150.0, 32.0);
                    flat(g, a, if s.video_types.len() < player::VIDEO.len() { "Marcar todos" } else { "Desmarcar todos" }, hover == Some(Act::AllExt));
                    ring(a, Act::AllExt);
                    hits.push((a, Act::AllExt));
                    y += 40.0;
                }
                Row::Associate => {
                    let a = r(x + 10.0, y + 2.0, cw - 20.0, 32.0);
                    flat(g, a, "Usar VibePlayer para los marcados", hover == Some(Act::Associate));
                    ring(a, Act::Associate);
                    hits.push((a, Act::Associate));
                    y += 44.0;
                }
                Row::Note(t) => { g.text(t, r(x + 10.0, y, cw - 10.0, 20.0), 12.0, false, Align::Left, SOFT); y += 20.0 }
                Row::Update => { let a = r(x + 10.0, y + 2.0, cw - 20.0, 32.0); flat(g, a, update, on); ring(a, act); hits.push((a, act)); y += 40.0 }
                Row::Folder => { let a = r(x + 10.0, y, cw - 20.0, 32.0); flat(g, a, &s.capture_folder, on); ring(a, act); hits.push((a, act)); y += 40.0 }
            }
        }
    }
    for (i, (t, a)) in [("Aceptar", Act::Accept), ("Cancelar", Act::Cancel)].into_iter().enumerate() {
        let b = r(w - 208.0 + 100.0 * i as f32, h - 42.0, 98.0, 32.0);
        flat(g, b, t, hover == Some(a));
        ring(b, a);
        hits.push((b, a));
    }
    let x = r(w - 46.0, 0.0, 46.0, 30.0);
    if hover == Some(Act::Cancel) { g.rect(x, 0x14FFFFFF) }
    g.icon(CROSS, r(x.x + 17.0, 9.0, 12.0, 12.0), 22.0, Paint::Stroke(1.9), SOFT);
    hits.insert(0, (x, Act::Cancel));
    hits
}
fn flat(g: &Gfx, a: R, t: &str, hover: bool) {
    g.rect(a, if hover { 0x3DFFFFFF } else { 0x24FFFFFF });
    g.text(t, r(a.x + 8.0, a.y, a.w - 16.0, a.h), 13.0, false, Align::Center, INK);
}
