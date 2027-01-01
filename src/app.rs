//! Ventanas e interfaz de VibePlayer.
//!
//! Los mensajes de Windows se convierten en eventos y pasan por una cola: así el estado nunca se toca
//! dos veces a la vez, aunque Windows llame a la ventana mientras se está atendiendo otro evento.
//!
//! El código se reparte en submódulos: `events` (cola, mensajes, teclado, ratón y menús), `overlay`
//! (barra de controles, OSD y dibujo), `playlist` (lista de reproducción), `settings_ui`
//! (configuración), `url` (diálogo para abrir enlaces), `calidad` (diálogo de calidad
//! experimental) y `compare` (comparación dividida con un segundo motor sin procesar). Este archivo
//! conserva el estado y el ciclo de vida.
use crate::{
    assoc,
    gfx::*,
    glass::{Glass, Pane},
    mpv::{Mpv, Msg},
    player::{self, Notice, Player},
    settings::{self, Settings},
    update::{self, Status},
    win::{self, Ask, Backdrop},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    sync::Mutex,
};
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::{
    Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED},
    DataExchange::COPYDATASTRUCT,
    LibraryLoader::GetModuleHandleW,
    Threading::*,
};
use windows::Win32::UI::{
    Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*,
};

mod calidad;
mod compare;
mod events;
mod overlay;
mod playlist;
mod settings_ui;
mod url;

use calidad::{draw_calidad, CalidadDialog, CalidadView};
use events::wndproc;
pub use events::{send, with};
use overlay::{draw_popup, popup_rows};
use settings_ui::{draw_config, page, Get, Look, Row};
use url::{draw_url, UrlDialog, UrlView};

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

const TABS: [(&str, char); 6] = [
    ("General", '\u{E713}'),
    ("Vídeo", '\u{E714}'),
    ("Audio", '\u{E767}'),
    ("Subtítulos", '\u{E7F0}'),
    ("Archivos", '\u{E8B7}'),
    ("Experimental", '\u{E9D9}'),
];

// ---------------------------------------------------------------- eventos

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mouse {
    Move,
    Down,
    Up,
    Double,
    Right,
}

pub enum Ev {
    Key(isize, u16),
    Mouse(isize, Mouse, i32, i32),
    CaptureLost(isize),
    Wheel(isize, f32),
    Leave(isize),
    Timer(usize),
    Layout,
    Resized(isize),
    Paint(isize),
    Drop(isize, Vec<String>),
    Engine(std::result::Result<Mpv, String>),
    Mpv(Msg),
    Asked(Ask, Vec<String>),
    Close(isize),
    Inactive,
    Scale(isize, f32),
    Update(Status),
    Sized,
    Focus(isize),
    Launched(Vec<String>),
    Length(String, f64),
    Char(isize, u32),
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static LATER: RefCell<Vec<(HWND, Ask)>> = const { RefCell::new(Vec::new()) };
    // Datos que hay que contestar a Windows en el acto, sin pasar por la cola.
    static MAIN: Cell<isize> = const { Cell::new(0) };
    static OVERLAY: Cell<isize> = const { Cell::new(0) };
    static CONFIG: Cell<isize> = const { Cell::new(0) };
    static URL: Cell<isize> = const { Cell::new(0) };
    static CALIDAD: Cell<isize> = const { Cell::new(0) };
    static FULL: Cell<bool> = const { Cell::new(false) };
    static CURSOR: Cell<Option<PCWSTR>> = const { Cell::new(Some(IDC_ARROW)) };
    static READY: Cell<bool> = const { Cell::new(false) };
    /// Zonas activas de la barra; fuera de ellas los clics atraviesan la ventana cuando no hay vídeo.
    static OVER_HITS: RefCell<Vec<R>> = const { RefCell::new(Vec::new()) };
}
static FROM_ENGINE: Mutex<VecDeque<Ev>> = Mutex::new(VecDeque::new());
const WM_ENGINE: u32 = WM_APP + 1;

fn id(h: HWND) -> isize {
    h.0 as isize
}
fn hwnd(i: isize) -> HWND {
    HWND(i as _)
}

/// Pone o quita una ventana de la barra de tareas. Windows exige ocultarla y mostrarla para que lo note.
fn taskbar(h: HWND, on: bool) {
    let on = on && !testing();
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let want = if on {
            (style & !WS_EX_TOOLWINDOW.0) | WS_EX_APPWINDOW.0
        } else {
            (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0
        };
        if want == style {
            return;
        }
        let visible = IsWindowVisible(h).as_bool();
        if visible {
            let _ = ShowWindow(h, SW_HIDE);
        }
        SetWindowLongPtrW(h, GWL_EXSTYLE, want as isize);
        if visible {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
    }
}

const MIN_WIDTH: f32 = 680.0;
/// Alto 16:9 para un ancho dado.
fn height_for(w: i32) -> i32 {
    (w as f32 * 9.0 / 16.0).round() as i32
}
/// El mayor ancho con proporción 16:9 que cabe en ese espacio.
fn fit_width(w: i32, h: i32, k: f32) -> i32 {
    if (height_for(w) - h).abs() <= 1 {
        return w;
    }
    w.min((h as f32 * 16.0 / 9.0).round() as i32)
        .max((MIN_WIDTH * k) as i32)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Nothing,
    Name,
    Min,
    Max,
    Close,
    Update,
    Play,
    Stop,
    Prev,
    Next,
    Frame,
    List,
    Boosts,
    Loop,
    Sound,
    Info,
    Shot,
    Subs,
    Mute,
    Seek,
    Volume,
    Boost(usize),
    ListAdd,
    ListClose,
    ListRow(usize),
    Tab(usize),
    Row(usize, usize),
    Slide(usize, usize),
    Zero(usize, usize),
    Ext(usize),
    AllExt,
    Associate,
    Accept,
    Cancel,
    UrlField,
    UrlPaste,
    UrlPlay,
    UrlCancel,
    UrlClose,
    UrlRecent(usize),
    Experimental,
    ExpGuard,
    CalidadClose,
    CalidadCompare,
    CalidadProfile(usize),
    CalidadSet(settings::ExpField, u8),
}
impl Act {
    /// Zonas del panel que no son un botón: sirven para mover la ventana.
    fn still(self) -> bool {
        matches!(self, Act::Nothing | Act::Name)
    }
    fn slider(self) -> bool {
        matches!(self, Act::Seek | Act::Volume | Act::Slide(..))
    }
}

pub struct Win {
    pub h: HWND,
    surf: Option<Surface>,
    pane: Option<Pane>,
    radius: f32,
    above: bool,
    pub hits: Vec<(R, Act)>,
    hover: Option<Act>,
    pressed: Option<Act>,
    scale: f32,
    dirty: bool,
    mouse: (f32, f32),
}
impl Win {
    fn new(h: HWND) -> Win {
        Win {
            h,
            surf: None,
            pane: None,
            radius: 0.0,
            above: true,
            hits: vec![],
            hover: None,
            pressed: None,
            scale: unsafe { GetDpiForWindow(h) } as f32 / 96.0,
            dirty: true,
            mouse: (0.0, 0.0),
        }
    }
    fn size(&self) -> (f32, f32) {
        let (a, b) = win::client(self.h);
        (a as f32 / self.scale, b as f32 / self.scale)
    }
    fn at(&self, x: f32, y: f32) -> Option<(R, Act)> {
        self.hits.iter().rev().find(|(r, _)| r.has(x, y)).copied()
    }
    fn paint(
        &mut self,
        g: &Gfx,
        f: impl FnOnce(&Gfx, f32, f32, Option<Act>) -> Vec<(R, Act)>,
    ) -> bool {
        self.dirty = false;
        let (pw, ph) = win::client(self.h);
        if pw <= 0 || ph <= 0 {
            return true;
        }
        let size = (pw as u32, ph as u32);
        if self.surf.is_none() {
            self.surf = g.surface(self.h, size, self.above).ok();
        }
        if let Some(p) = &self.pane {
            p.shape(pw as f32, ph as f32, self.radius * self.scale)
        }
        let Some(s) = self.surf.as_mut() else {
            return false;
        };
        let (scale, hover) = (self.scale, self.hover);
        let mut hits = vec![];
        let ok = g
            .draw(s, size, scale, |g| {
                hits = f(g, pw as f32 / scale, ph as f32 / scale, hover)
            })
            .is_ok();
        self.hits = hits;
        ok
    }
}

#[derive(Clone)]
pub enum Cmd {
    None,
    Open,
    Url,
    Toggle,
    Stop,
    Prev,
    Next,
    Chapter(usize),
    Track(String, String),
    LoadSub,
    Info,
    Full,
    Rotate,
    Config,
    Exit,
    Do(Act),
    Pick(usize, usize, String),
}
#[derive(Clone)]
pub struct Item {
    pub label: String,
    key: &'static str,
    pub on: bool,
    checked: bool,
    line: bool,
    cmd: Cmd,
    pub sub: Vec<Item>,
}
fn item(label: &str, key: &'static str, on: bool, cmd: Cmd) -> Item {
    Item {
        label: label.into(),
        key,
        on,
        checked: false,
        line: false,
        cmd,
        sub: vec![],
    }
}
fn line() -> Item {
    Item {
        line: true,
        on: false,
        ..item("", "", false, Cmd::None)
    }
}
fn group(label: &str, sub: Vec<Item>) -> Item {
    Item {
        sub: sub.clone(),
        ..item(label, "", !sub.is_empty(), Cmd::None)
    }
}

pub struct Popup {
    pub w: Win,
    pub items: Vec<Item>,
    sel: Option<usize>,
    scroll: f32,
}

const BOOSTS: [(&str, Get<bool>); 5] = [
    ("Movimiento más fluido", |s| &mut s.smooth),
    ("Realce de detalle", |s| &mut s.detail),
    ("Realce de luz", |s| &mut s.light),
    ("HDR automático", |s| &mut s.auto_hdr),
    ("Refuerzo de audio", |s| &mut s.audio_boost),
];

pub struct Config {
    pub w: Win,
    pub tab: usize,
    old: Settings,
    focus: Option<Act>,
}
pub struct List {
    pub w: Win,
    scroll: f32,
    sel: Option<usize>,
    at: Option<RECT>,
}

#[derive(Clone, Copy, PartialEq)]
enum Open {
    None,
    Boosts,
    Sound,
}

const T_HIDE: usize = 1;
const T_OSD: usize = 2;
const T_INFO: usize = 3;
const T_TIP: usize = 4;
const T_PERF: usize = 5;
const T_SCALE: usize = 6;
const T_COMPARE: usize = 7;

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
    pub url: Option<UrlDialog>,
    pub calidad: Option<CalidadDialog>,
    compare: Option<compare::Compare>,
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
    /// La protección de rendimiento está vigilando.
    perf_timer: bool,
    perf_last: Option<f64>,
    perf_good: u8,
}

/// Cómo abrir la ventana. Las pruebas la abren sin tomar el foco.
#[derive(Clone, Copy)]
pub struct Options {
    pub activate: bool,
    pub at: Option<(i32, i32)>,
}

fn create(
    ex: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    class: PCWSTR,
    title: &str,
    a: RECT,
    owner: HWND,
) -> Result<HWND> {
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        CreateWindowExW(
            ex,
            class,
            &HSTRING::from(title),
            style,
            a.left,
            a.top,
            a.right - a.left,
            a.bottom - a.top,
            owner,
            None,
            inst,
            None,
        )
    }
}
const CLASS: PCWSTR = w!("VibePlayer");
/// La ventana principal tiene su propia clase para que otro VibePlayer la encuentre.
const MAIN_CLASS: PCWSTR = w!("VibePlayer.Principal");
/// Las pruebas no hablan con un VibePlayer abierto ni aparecen en su barra de tareas.
const MAIN_CLASS_TEST: PCWSTR = w!("VibePlayer.Principal.Pruebas");
const LAUNCH: usize = 0x56425031;
const IN_USE: PCWSTR = w!("VibePlayer.EnUso");
const IN_USE_TEST: PCWSTR = w!("VibePlayer.EnUso.Pruebas");
const FRAME: WINDOW_STYLE = WINDOW_STYLE(
    WS_POPUP.0
        | WS_THICKFRAME.0
        | WS_CAPTION.0
        | WS_MINIMIZEBOX.0
        | WS_MAXIMIZEBOX.0
        | WS_CLIPCHILDREN.0,
);

fn testing() -> bool {
    std::env::var_os("VIBEPLAYER_PRUEBAS").is_some()
}

/// Estilo extra de las ventanas de prueba: ocultas de la barra de tareas y sin poder activarse.
fn test_ex() -> WINDOW_EX_STYLE {
    if testing() {
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
    } else {
        WINDOW_EX_STYLE(0)
    }
}

fn main_class() -> PCWSTR {
    if testing() {
        MAIN_CLASS_TEST
    } else {
        MAIN_CLASS
    }
}

fn in_use() -> PCWSTR {
    if testing() {
        IN_USE_TEST
    } else {
        IN_USE
    }
}

/// Crea la ventana y arranca el motor.
pub fn start(files: Vec<String>, opts: Options) -> std::result::Result<(), String> {
    let e = |e: windows::core::Error| e.message();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let inst: HINSTANCE = GetModuleHandleW(None).map_err(e)?.into();
        for class in [CLASS, main_class()] {
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: inst,
                hIcon: win::app_icon(GetSystemMetrics(SM_CXICON)),
                hIconSm: win::app_icon(GetSystemMetrics(SM_CXSMICON)),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class,
                ..Default::default()
            });
        }
        // El instalador espera a que se suelte este aviso; y la app, a que termine una instalación en curso.
        let _ = CreateMutexW(None, false, in_use());
        if !testing() {
            for _ in 0..150 {
                let Ok(m) = OpenMutexW(
                    SYNCHRONIZATION_SYNCHRONIZE,
                    false,
                    w!("VibePlayer.Instalando"),
                ) else {
                    break;
                };
                let _ = CloseHandle(m);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        let mut settings = Settings::load();
        settings.volume = settings.volume.clamp(0.0, 100.0);
        let gfx = Gfx::new(&settings.ui_font).map_err(e)?;

        let k = GetDpiForSystem() as f32 / 96.0;
        let work = win::monitor(HWND::default()).1;
        let ww = ((settings.window_width.clamp(MIN_WIDTH, 16000.0) * k).round() as i32)
            .min(fit_width(work.right - work.left, work.bottom - work.top, k));
        let hh = height_for(ww);
        let (x, y) = opts.at.unwrap_or((
            work.left + (work.right - work.left - ww) / 2,
            work.top + (work.bottom - work.top - hh) / 2,
        ));
        let a = RECT {
            left: x,
            top: y,
            right: x + ww,
            bottom: y + hh,
        };
        let main = create(
            WS_EX_NOREDIRECTIONBITMAP
                | if testing() {
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
                } else {
                    WS_EX_APPWINDOW
                },
            FRAME,
            main_class(),
            "VibePlayer",
            a,
            HWND::default(),
        )
        .map_err(e)?;
        MAIN.set(id(main));
        win::decorate(main, Backdrop::Mica);
        let _ = SetWindowPos(
            main,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let stage = create(
            WINDOW_EX_STYLE(0),
            WS_CHILD | WS_CLIPCHILDREN | WINDOW_STYLE(4),
            w!("STATIC"),
            "",
            RECT {
                left: 0,
                top: 0,
                right: 10,
                bottom: 10,
            },
            main,
        )
        .map_err(e)?;
        let blur = Glass::new().ok();
        let mut glass = vec![];
        for radius in [30.0, 22.0, 22.0, 22.0, 22.0] {
            let h = create(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                WS_POPUP,
                CLASS,
                "",
                RECT::default(),
                main,
            )
            .map_err(e)?;
            win::decorate(h, Backdrop::None);
            glass.push((
                h,
                R::default(),
                blur.as_ref().and_then(|b| b.pane(h).ok()),
                radius,
            ));
        }
        // La barra es la única ventana activable sin vídeo; con vídeo, WM_MOUSEACTIVATE le quita el foco.
        // Sin vídeo la barra ocupa la entrada de la barra de tareas; al reproducir se la cede a la ventana principal.
        let over = create(
            if testing() {
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
            } else {
                WS_EX_APPWINDOW
            } | WS_EX_NOREDIRECTIONBITMAP,
            WS_POPUP,
            CLASS,
            "VibePlayer",
            a,
            main,
        )
        .map_err(e)?;
        OVERLAY.set(id(over));
        win::decorate(over, Backdrop::None);
        DragAcceptFiles(over, true);
        DragAcceptFiles(main, true);

        let (volume, on_top, zoomed) = (settings.volume, settings.on_top, settings.maximized);
        let mut player = Player::new(settings);
        if !files.is_empty() {
            player.open(files)
        }
        let app = App {
            gfx,
            player,
            main: Win {
                above: false,
                ..Win::new(main)
            },
            over: Win::new(over),
            stage,
            glass,
            blur,
            list: None,
            config: None,
            url: None,
            calidad: None,
            compare: None,
            popups: vec![],
            panel: true,
            open: Open::None,
            info: None,
            osd: None,
            tip: None,
            tip_on: false,
            down: None,
            before: Default::default(),
            main_shown: false,
            shown_once: false,
            zoomed,
            opts,
            placed: Default::default(),
            update: Status::Idle,
            restart: false,
            launched: std::time::Instant::now(),
            defaults: vec![],
            lengths: HashMap::new(),
            lift: 0,
            perf_timer: false,
            perf_last: None,
            perf_good: 0,
        };
        APP.with(|c| *c.borrow_mut() = Some(app));
        send(Ev::Layout);
        let _ = ShowWindow(over, SW_SHOWNOACTIVATE);
        if on_top {
            with(|a| a.top(true))
        }
        send(Ev::Layout);
        READY.set(true);

        // libmpv pesa unos 100 MB: se carga en otro hilo para que la ventana aparezca enseguida.
        let (target, wid) = (id(main), id(stage));
        let post = move |ev: Ev| {
            FROM_ENGINE.lock().unwrap().push_back(ev);
            let _ = PostMessageW(hwnd(target), WM_ENGINE, WPARAM(0), LPARAM(0));
        };
        std::thread::spawn(move || {
            post(Ev::Engine(player::start_engine(wid, volume, move |m| {
                post(Ev::Mpv(m))
            })))
        });
        with(|a| {
            if a.player.settings.auto_update {
                a.check_update(false)
            }
        });
    }
    Ok(())
}

/// Si ya hay un VibePlayer abierto, le entrega los archivos y devuelve `true`.
fn hand_over(files: &[String]) -> bool {
    if testing() {
        return false;
    }
    // La otra ventana puede tener otra carpeta de trabajo: las rutas van completas.
    let full: Vec<String> = files
        .iter()
        .map(|f| {
            if f.contains("://") {
                f.clone()
            } else {
                std::path::absolute(f).map_or(f.clone(), |p| p.to_string_lossy().into_owned())
            }
        })
        .collect();
    let json = serde_json::to_vec(&full).unwrap_or_default();
    unsafe {
        for _ in 0..100 {
            // La ventana puede estar oculta (solo la barra): se le entregan igualmente los archivos.
            if let Ok(h) = FindWindowW(main_class(), None) {
                let (mut pid, mut answer) = (0, 0);
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let d = COPYDATASTRUCT {
                    dwData: LAUNCH,
                    cbData: json.len() as u32,
                    lpData: json.as_ptr() as _,
                };
                let _ = SendMessageTimeoutW(
                    h,
                    WM_COPYDATA,
                    WPARAM(0),
                    LPARAM(&d as *const _ as _),
                    SMTO_ABORTIFHUNG,
                    5000,
                    Some(&mut answer),
                );
                if answer == 1 {
                    return true;
                }
            }
            // Quien crea el aviso es el primero y sigue adelante; se conserva hasta que termina el proceso.
            let Ok(m) = CreateMutexW(None, false, in_use()) else {
                return false;
            };
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return false;
            }
            let _ = CloseHandle(m);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    false
}

pub fn run(files: Vec<String>) -> std::result::Result<(), String> {
    if hand_over(&files) {
        return Ok(());
    }
    start(
        files,
        Options {
            activate: true,
            at: None,
        },
    )?;
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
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
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }
}

/// Libera el estado de la aplicación antes de terminar (las pruebas no pasan por `run`).
pub fn shutdown() {
    APP.with(|a| {
        let _ = a.borrow_mut().take();
    });
    READY.set(false);
}

pub fn clock(s: f64) -> String {
    let t = s.max(0.0) as u64;
    format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

impl App {
    fn win(&mut self, h: isize) -> Option<&mut Win> {
        if id(self.main.h) == h {
            return Some(&mut self.main);
        }
        if id(self.over.h) == h {
            return Some(&mut self.over);
        }
        if let Some(c) = self.config.as_mut().filter(|c| id(c.w.h) == h) {
            return Some(&mut c.w);
        }
        if let Some(u) = self.url.as_mut().filter(|u| id(u.w.h) == h) {
            return Some(&mut u.w);
        }
        if let Some(q) = self.calidad.as_mut().filter(|q| id(q.w.h) == h) {
            return Some(&mut q.w);
        }
        if let Some(l) = self.list.as_mut().filter(|l| id(l.w.h) == h) {
            return Some(&mut l.w);
        }
        self.popups
            .iter_mut()
            .map(|p| &mut p.w)
            .find(|w| id(w.h) == h)
    }

    /// Pone al día todo lo que depende del reproductor.
    pub fn sync(&mut self) {
        let title = self.player.name();
        let text = title.map_or("VibePlayer".into(), |n| format!("{n} - VibePlayer"));
        unsafe {
            let mut b = [0u16; 600];
            let n = GetWindowTextW(self.main.h, &mut b) as usize;
            if String::from_utf16_lossy(&b[..n]) != text {
                let _ = SetWindowTextW(self.main.h, &HSTRING::from(text));
                self.over.dirty = true;
                if let Some(l) = &mut self.list {
                    l.w.dirty = true
                }
            }
            // Sin video se oculta la superficie negra para que se vea Mica.
            if IsWindowVisible(self.stage).as_bool() != self.player.loaded {
                let _ = ShowWindow(
                    self.stage,
                    if self.player.loaded {
                        SW_SHOWNA
                    } else {
                        SW_HIDE
                    },
                );
                self.over.dirty = true;
                self.main.dirty = true
            }
        }
        if self.player.loaded != self.main_shown {
            self.set_main(self.player.loaded)
        }
        if !self.player.loaded {
            self.panel = true;
            if self.info.take().is_some() {
                self.stop(T_INFO)
            }
            CURSOR.set(Some(IDC_ARROW));
        }
        if let Some(l) = &mut self.list {
            if l.sel != self.player.index {
                l.sel = self.player.index;
                l.w.dirty = true
            }
        }
        if let Some(n) = self.player.notice.take() {
            self.osd = Some(n);
            self.after(T_OSD, 1200);
            self.over.dirty = true
        }
        if self.player.settings.experimental && self.open == Open::Boosts {
            self.open = Open::None;
        }
        let want_perf = self.player.settings.experimental
            && self.player.settings.exp_perf_guard
            && self.player.loaded;
        if want_perf {
            if !self.perf_timer {
                self.perf_timer = true;
                self.perf_last = None;
                self.perf_good = 0;
                self.after(T_PERF, 2000);
            }
        } else if self.perf_timer {
            self.perf_timer = false;
            self.stop(T_PERF);
            self.perf_last = None;
            self.perf_good = 0;
            if self.player.exp_perf_level != 0 {
                self.player.exp_perf_level = 0;
                self.player.apply();
            }
            if let Some(q) = &mut self.calidad {
                q.w.dirty = true;
            }
        }
        self.over.dirty |= self.panel;
        self.find_lengths();
    }

    /// La ventana que debe tener el foco: la del vídeo si está abierta; si no, la barra.
    fn focus_window(&self) -> HWND {
        if self.player.loaded {
            self.main.h
        } else {
            self.over.h
        }
    }

    /// Muestra u oculta la ventana del vídeo sin cambiar su tamaño ni su posición.
    fn set_main(&mut self, show: bool) {
        if show == self.main_shown {
            return;
        }
        let h = self.main.h;
        if show {
            taskbar(self.over.h, false);
            unsafe {
                if self.zoomed {
                    let _ = ShowWindow(h, SW_SHOWMAXIMIZED);
                } else if self.opts.activate {
                    let _ = ShowWindow(h, SW_SHOW);
                } else {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }
            }
            self.main_shown = true;
            let first = !self.shown_once;
            self.shown_once = true;
            self.layout();
            if first && self.player.settings.app_fullscreen && !FULL.get() {
                self.fullscreen();
            }
            if self.opts.activate {
                unsafe {
                    let _ = SetForegroundWindow(h);
                }
            }
        } else {
            unsafe {
                self.zoomed = IsZoomed(h).as_bool();
                let _ = ShowWindow(h, SW_HIDE);
            }
            taskbar(self.over.h, true);
            self.main_shown = false;
            self.over.dirty = true;
            if self.opts.activate {
                unsafe {
                    let _ = SetForegroundWindow(self.over.h);
                }
            }
        }
    }

    fn after(&self, t: usize, ms: u32) {
        unsafe {
            SetTimer(self.main.h, t, ms, None);
        }
    }

    fn stop(&self, t: usize) {
        unsafe {
            let _ = KillTimer(self.main.h, t);
        }
    }

    fn layout(&mut self) {
        unsafe {
            if IsIconic(self.main.h).as_bool() {
                self.over.dirty = true;
                return;
            }
            let (cw, ch) = win::client(self.main.h);
            let mut o = POINT::default();
            let _ = ClientToScreen(self.main.h, &mut o);
            let a = RECT {
                left: o.x,
                top: o.y,
                right: o.x + cw,
                bottom: o.y + ch.max(1),
            };
            if a == self.placed {
                return;
            }
            let resized = (a.right - a.left, a.bottom - a.top)
                != (
                    self.placed.right - self.placed.left,
                    self.placed.bottom - self.placed.top,
                );
            self.placed = a;
            if resized {
                let _ = SetWindowPos(
                    self.stage,
                    None,
                    0,
                    0,
                    cw,
                    ch.max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if self.player.settings.experimental && self.player.loaded {
                    self.after(T_SCALE, 180);
                }
            }
            let _ = SetWindowPos(
                self.over.h,
                None,
                a.left,
                a.top,
                cw,
                a.bottom - a.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            for g in &mut self.glass {
                g.1 = r(-1.0, 0.0, 0.0, 0.0)
            }
            self.main.dirty |= resized;
            if resized {
                self.over.dirty = true
            } else {
                self.place_glass()
            }
        }
    }

    /// Un vidrio detrás de cada panel, entre el video y los controles.
    fn place_glass(&mut self) {
        let (w, h) = self.over.size();
        let a = self.areas(w, h);
        let shown = unsafe { !IsIconic(self.main.h).as_bool() };
        let want = [
            (a.panel, self.panel),
            (a.boosts, self.open == Open::Boosts),
            (a.sound, self.open == Open::Sound),
            (a.info, self.info.is_some()),
            (a.osd, self.osd.is_some()),
        ];
        let k = self.over.scale;
        for (g, (at, on)) in self.glass.iter_mut().zip(want) {
            let at = if on && shown { at } else { R::default() };
            if g.1 == at {
                continue;
            }
            g.1 = at;
            unsafe {
                let _ = if at == R::default() {
                    SetWindowPos(
                        g.0,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                } else {
                    let (x, y) = ((at.x * k).round() as i32, (at.y * k).round() as i32);
                    SetWindowPos(
                        g.0,
                        self.over.h,
                        self.placed.left + x,
                        self.placed.top + y,
                        ((at.x + at.w) * k).round() as i32 - x,
                        ((at.y + at.h) * k).round() as i32 - y,
                        SWP_SHOWWINDOW | SWP_NOACTIVATE,
                    )
                };
            }
            if let Some(p) = &g.2 {
                p.shape((at.w * k).round(), (at.h * k).round(), g.3 * k)
            }
        }
        // Con los controles a la vista, los subtítulos suben para no quedar detrás. libmpv mide en 720 líneas.
        let lift = if self.panel {
            (BELOW / h.max(1.0) * 720.0) as i32 + 10
        } else {
            14
        };
        if self.player.mpv.is_some() && lift != self.lift {
            self.lift = lift;
            self.player.set("sub-margin-y", &lift.to_string())
        }
        self.place_list(w, h);
    }

    pub fn act(&mut self, a: Act) {
        let p = &mut self.player;
        match a {
            Act::Play => {
                if !p.loaded && p.items.is_empty() {
                    self.ask(Ask::Open)
                } else {
                    p.toggle()
                }
            }
            Act::Stop => p.stop(),
            Act::Prev => p.previous(),
            Act::Next => p.next(),
            Act::Frame => p.frame(),
            Act::Loop => p.toggle_loop(),
            Act::Shot => p.capture(),
            Act::Subs => p.toggle_subs(),
            Act::Mute => p.toggle_mute(),
            Act::List => self.toggle_list(),
            Act::Info => self.toggle_info(),
            Act::Boosts => {
                if p.settings.experimental {
                    self.open_calidad()
                } else if self.open == Open::Boosts {
                    self.open = Open::None
                } else {
                    self.open = Open::Boosts
                }
            }
            Act::Sound => {
                self.open = if self.open == Open::Sound {
                    Open::None
                } else {
                    Open::Sound
                }
            }
            Act::Boost(i) => {
                if !p.settings.experimental {
                    let v = BOOSTS[i].1(&mut p.settings);
                    *v = !*v;
                    p.apply();
                    p.settings.save();
                    if BOOSTS[i].0.starts_with("HDR")
                        && p.settings.auto_hdr
                        && p.loaded
                        && !p.hdr_output()
                    {
                        p.notice = Some(Notice::Text("Activa HDR en Windows para notarlo".into()))
                    }
                }
            }
            Act::Experimental => self.edit(|s| s.experimental = !s.experimental),
            Act::ExpGuard => self.edit(|s| s.exp_perf_guard = !s.exp_perf_guard),
            Act::CalidadClose => self.close_calidad(),
            Act::CalidadCompare => self.cal_compare(!self.player.exp_compare),
            Act::CalidadProfile(i) => self.cal_set_profile(i),
            Act::CalidadSet(f, v) => self.cal_set_field(f, v),
            Act::Update => self.update_click(),
            Act::Min => {
                if self.player.loaded {
                    unsafe {
                        let _ = ShowWindow(self.main.h, SW_MINIMIZE);
                    }
                }
            }
            Act::Max => {
                if self.player.loaded {
                    self.maximize()
                }
            }
            Act::Close => self.quit(),
            Act::ListAdd => self.ask(Ask::Add),
            Act::ListClose => self.toggle_list(),
            Act::ListRow(i) => {
                if let Some(l) = &mut self.list {
                    l.sel = Some(i);
                    l.w.dirty = true
                }
            }
            Act::Tab(i) => {
                if let Some(c) = &mut self.config {
                    c.tab = i;
                    c.w.dirty = true
                }
            }
            Act::Row(c, i) => self.row(c, i),
            Act::Zero(c, i) => self.delay(c, i, 0),
            Act::Ext(i) => self.edit(|s| {
                let e = player::VIDEO[i];
                if s.video_types.iter().any(|t| t == e) {
                    s.video_types.retain(|t| t != e)
                } else {
                    s.video_types.push(e.into())
                }
            }),
            Act::AllExt => self.edit(|s| {
                s.video_types = if s.video_types.len() < player::VIDEO.len() {
                    player::VIDEO.iter().map(|e| e.to_string()).collect()
                } else {
                    vec![]
                }
            }),
            Act::Associate => {
                // Es una orden inmediata: «Cancelar» ya no la deshace, así que la selección se guarda.
                let types = self.player.settings.video_types.clone();
                if let Some(c) = &mut self.config {
                    c.old.video_types = types.clone();
                    c.old.save()
                }
                if assoc::register(&types) {
                    assoc::open_settings()
                } else {
                    self.player.notice =
                        Some(Notice::Text("No se pudieron registrar los formatos".into()))
                }
                self.refresh_defaults();
            }
            Act::Accept => self.close_config(true),
            Act::Cancel => self.close_config(false),
            Act::Nothing
            | Act::Name
            | Act::Seek
            | Act::Volume
            | Act::Slide(..)
            | Act::UrlField
            | Act::UrlPaste
            | Act::UrlPlay
            | Act::UrlCancel
            | Act::UrlClose
            | Act::UrlRecent(..) => {}
        }
        self.over.dirty = true;
        self.sync();
    }

    fn run(&mut self, c: Cmd) {
        match c {
            Cmd::None => {}
            Cmd::Open => self.ask(Ask::Open),
            Cmd::Url => self.open_url(),
            Cmd::Toggle => self.player.toggle(),
            Cmd::Stop => self.player.stop(),
            Cmd::Prev => self.player.previous(),
            Cmd::Next => self.player.next(),
            Cmd::Chapter(i) => self.player.chapter(i),
            Cmd::Track(k, i) => self.player.select(&k, &i),
            Cmd::LoadSub => self.ask(Ask::Subtitle),
            Cmd::Info => self.toggle_info(),
            Cmd::Full => self.fullscreen(),
            Cmd::Rotate => self.player.rotate(),
            Cmd::Config => self.open_config(),
            Cmd::Do(a) => self.act(a),
            Cmd::Exit => {
                self.quit();
                return;
            }
            Cmd::Pick(c, i, v) => {
                let tab = self.config.as_ref().map_or(0, |c| c.tab);
                if let Row::Pick(_, _, get) = page(tab, self.player.settings.experimental)[c][i] {
                    self.edit(|s| *get(s) = v)
                }
            }
        }
        self.sync();
    }

    fn ask(&mut self, what: Ask) {
        let owner = if what == Ask::Folder {
            self.config.as_ref().map_or(self.main.h, |c| c.w.h)
        } else {
            self.focus_window()
        };
        LATER.with(|l| l.borrow_mut().push((owner, what)));
    }

    fn toggle_info(&mut self) {
        if !self.player.loaded {
            return;
        }
        if self.info.take().is_some() {
            self.stop(T_INFO)
        } else {
            self.info = Some(self.player.details());
            self.after(T_INFO, 1000)
        }
        self.over.dirty = true;
    }

    pub fn step_volume(&mut self, d: f64) {
        let v = (self.player.volume + d).clamp(0.0, 100.0);
        self.player.set_volume(v);
        self.player.notice = Some(Notice::Text(format!("Volumen {v:.0} %")));
        self.sync();
    }

    fn top(&self, on: bool) {
        unsafe {
            let _ = SetWindowPos(
                self.main.h,
                if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub fn maximize(&mut self) {
        if FULL.get() {
            return self.fullscreen();
        }
        unsafe {
            let _ = ShowWindow(
                self.main.h,
                if IsZoomed(self.main.h).as_bool() {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                },
            );
        }
    }

    pub fn fullscreen(&mut self) {
        let h = self.main.h;
        unsafe {
            if !FULL.get() {
                self.before.length = size_of::<WINDOWPLACEMENT>() as u32;
                let _ = GetWindowPlacement(h, &mut self.before);
                FULL.set(true);
                SetWindowLongPtrW(
                    h,
                    GWL_STYLE,
                    (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN | WS_MINIMIZEBOX).0 as _,
                );
                let m = win::monitor(h).0;
                let _ = SetWindowPos(
                    h,
                    None,
                    m.left,
                    m.top,
                    m.right - m.left,
                    m.bottom - m.top,
                    SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            } else {
                FULL.set(false);
                SetWindowLongPtrW(h, GWL_STYLE, (FRAME | WS_VISIBLE).0 as _);
                let _ = SetWindowPlacement(h, &self.before);
                let _ = SetWindowPos(
                    h,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        self.placed = Default::default();
        self.over.dirty = true;
        self.layout();
        self.show_panel();
    }

    /// Vuelve a dibujar los controles; se usa en las pruebas.
    pub fn repaint(&mut self) {
        self.over.dirty = true
    }

    fn check_update(&mut self, manual: bool) {
        self.update = Status::Checking;
        let target = id(self.main.h);
        std::thread::spawn(move || {
            // Primero la reproducción; después, la red.
            if !manual {
                std::thread::sleep(std::time::Duration::from_secs(5))
            }
            let s = update::check(manual);
            FROM_ENGINE.lock().unwrap().push_back(Ev::Update(s));
            unsafe {
                let _ = PostMessageW(hwnd(target), WM_ENGINE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn update_click(&mut self) {
        match self.update {
            Status::Ready(..) => {
                self.restart = true;
                self.quit()
            }
            Status::Available(_) => unsafe {
                ShellExecuteW(
                    self.main.h,
                    w!("open"),
                    &HSTRING::from(update::PAGE),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
            },
            Status::Checking => {}
            _ => {
                self.check_update(true);
                if let Some(c) = &mut self.config {
                    c.w.dirty = true
                }
            }
        }
    }

    /// Anota el tamaño normal de la ventana, aunque ahora esté maximizada o en pantalla completa.
    fn keep_size(&mut self) {
        let mut p = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if FULL.get() {
            p = self.before
        } else if unsafe { GetWindowPlacement(self.main.h, &mut p) }.is_err() {
            return;
        }
        let (r, k) = (p.rcNormalPosition, self.main.scale);
        let hidden = !FULL.get() && unsafe { !IsWindowVisible(self.main.h).as_bool() };
        let s = &mut self.player.settings;
        (s.window_width, s.window_height) =
            ((r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k);
        s.maximized = if hidden {
            self.zoomed
        } else {
            p.showCmd == SW_SHOWMAXIMIZED.0 as u32
                || (p.showCmd == SW_SHOWMINIMIZED.0 as u32
                    && p.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0)
        };
    }

    /// Estado de las actualizaciones y el botón que le corresponde.
    fn update_text(&self) -> (String, &'static str) {
        let v = update::version();
        match &self.update {
            Status::Idle => (format!("Versión {v}"), "Buscar ahora"),
            Status::Checking => (format!("Versión {v} · Buscando…"), ""),
            Status::Latest => (format!("Versión {v} · Estás al día"), "Buscar ahora"),
            Status::Failed => (format!("Versión {v} · No se pudo comprobar"), "Reintentar"),
            Status::Ready(n, _) => (format!("Versión {n} descargada"), "Reiniciar y actualizar"),
            Status::Available(n) => (format!("Hay una versión nueva: {n}"), "Descargar"),
        }
    }

    pub fn quit(&mut self) {
        READY.set(false);
        self.close_popups(0);
        if self.url.is_some() {
            self.close_url()
        }
        if self.calidad.is_some() {
            self.close_calidad()
        }
        if self.compare.is_some() {
            self.discard_split_compare();
        }
        if self.config.is_some() {
            self.close_config(false)
        }
        self.keep_size();
        unsafe {
            let _ = ShowWindow(self.over.h, SW_HIDE);
            for g in &self.glass {
                let _ = ShowWindow(g.0, SW_HIDE);
            }
            let _ = ShowWindow(self.main.h, SW_HIDE);
            self.player.close();
            if let Status::Ready(_, f) = &self.update {
                if self.restart || self.player.settings.auto_update {
                    update::install(f, self.restart);
                }
            }
            PostQuitMessage(0);
        }
    }

    /// Ventana sin bordes con vidrio y esquinas curvas.
    fn glazed(&self, h: HWND, radius: f32) -> Win {
        win::decorate(h, Backdrop::None);
        Win {
            pane: self.blur.as_ref().and_then(|b| b.pane(h).ok()),
            radius,
            ..Win::new(h)
        }
    }

    /// Cambia los ajustes y los aplica al momento.
    pub fn edit(&mut self, f: impl FnOnce(&mut Settings)) {
        let top = self.player.settings.on_top;
        let before = (
            self.player.settings.experimental,
            self.player.settings.exp_values(),
        );
        f(&mut self.player.settings);
        let after = (
            self.player.settings.experimental,
            self.player.settings.exp_values(),
        );
        if before != after {
            self.player.exp_perf_level = 0;
            self.perf_last = None;
            self.perf_good = 0;
        }
        let s = &self.player.settings;
        if s.experimental {
            self.open = Open::None;
        }
        if s.on_top != top {
            self.top(s.on_top)
        }
        self.gfx.set_font(&s.ui_font);
        self.player.apply();
        self.over.dirty = true;
        self.over.dirty = true;
        if let Some(l) = &mut self.list {
            l.w.dirty = true
        }
        if let Some(c) = &mut self.config {
            c.w.dirty = true
        }
        if let Some(q) = &mut self.calidad {
            q.w.dirty = true
        }
    }

    pub fn redraw(&mut self) {
        let mut ok = true;
        if self.main.dirty {
            let blank = Win::new(self.main.h);
            let mut w = std::mem::replace(&mut self.main, blank);
            ok &= w.paint(&self.gfx, |_, _, _, _| vec![]);
            self.main = w
        }
        if self.over.dirty {
            self.place_glass();
            let blank = Win::new(self.over.h);
            let mut w = std::mem::replace(&mut self.over, blank);
            let mouse = w.mouse;
            ok &= w.paint(&self.gfx, |g, ww, hh, h| {
                self.draw_over(g, ww, hh, h, mouse)
            });
            self.over = w;
            OVER_HITS.with(|h| {
                let mut h = h.borrow_mut();
                h.clear();
                h.extend(self.over.hits.iter().map(|(r, _)| *r));
            });
        }
        if let Some(mut l) = self.list.take_if(|l| l.w.dirty) {
            let (scroll, sel) = (l.scroll, l.sel);
            ok &= l.w.paint(&self.gfx, |g, w, h, o| {
                self.draw_list(g, w, h, o, scroll, sel)
            });
            self.list = Some(l)
        }
        if let Some(mut c) = self.config.take_if(|c| c.w.dirty) {
            let mut s = self.player.settings.clone();
            let look = Look {
                tab: c.tab,
                focus: c.focus,
                update: self.update_text(),
                defaults: &self.defaults,
            };
            ok &= c.w.paint(&self.gfx, |g, w, h, o| {
                draw_config(g, w, h, o, &mut s, look)
            });
            self.config = Some(c);
        }
        if let Some(mut u) = self.url.take_if(|u| u.w.dirty) {
            let recent = self.player.settings.recent_urls.clone();
            let view = UrlView {
                text: u.text.clone(),
                caret: u.caret,
                sel: u.sel,
                error: u.error.clone(),
            };
            ok &= u.w.paint(&self.gfx, |g, w, h, hover| {
                draw_url(g, w, h, hover, &view, &recent)
            });
            self.url = Some(u);
        }
        if let Some(mut q) = self.calidad.take_if(|q| q.w.dirty) {
            let view = CalidadView::from(&self.player);
            ok &= q.w.paint(&self.gfx, |g, w, h, hover| {
                draw_calidad(g, w, h, hover, &view)
            });
            self.calidad = Some(q);
        }
        for i in 0..self.popups.len() {
            if !self.popups[i].w.dirty {
                continue;
            }
            let mut p = self.popups.remove(i);
            let blank = Win::new(p.w.h);
            let mut w = std::mem::replace(&mut p.w, blank);
            ok &= w.paint(&self.gfx, |g, ww, hh, _| {
                draw_popup(g, ww, hh, &p, popup_rows(&p, ww))
            });
            p.w = w;
            self.popups.insert(i, p);
        }
        if !ok {
            self.recover()
        }
    }

    /// Si la tarjeta gráfica se reinicia, se vuelven a crear las superficies.
    fn recover(&mut self) {
        let Ok(g) = Gfx::new(&self.player.settings.ui_font) else {
            return;
        };
        let wins = [&mut self.main, &mut self.over]
            .into_iter()
            .chain(self.list.as_mut().map(|l| &mut l.w))
            .chain(self.config.as_mut().map(|c| &mut c.w))
            .chain(self.url.as_mut().map(|u| &mut u.w))
            .chain(self.calidad.as_mut().map(|q| &mut q.w))
            .chain(self.popups.iter_mut().map(|p| &mut p.w));
        for w in wins {
            w.surf = None;
            w.dirty = true
        }
        self.gfx = g;
        self.after(T_TIP, 200);
    }
}
