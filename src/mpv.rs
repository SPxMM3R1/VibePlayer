//! Envoltorio mínimo de la API cliente de libmpv, cargada en tiempo de ejecución.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::{s, PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
};

type H = *mut c_void;
type Str = *const c_char;

#[derive(Clone, Copy)]
struct Api {
    create: unsafe extern "C" fn() -> H,
    initialize: unsafe extern "C" fn(H) -> c_int,
    destroy: unsafe extern "C" fn(H),
    set_option: unsafe extern "C" fn(H, Str, Str) -> c_int,
    set: unsafe extern "C" fn(H, Str, Str) -> c_int,
    get: unsafe extern "C" fn(H, Str) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    command: unsafe extern "C" fn(H, *const Str) -> c_int,
    observe: unsafe extern "C" fn(H, u64, Str, c_int) -> c_int,
    wait: unsafe extern "C" fn(H, f64) -> *const Event,
    wakeup: unsafe extern "C" fn(H),
    error: unsafe extern "C" fn(c_int) -> Str,
}

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    reply: u64,
    data: *const c_void,
}
#[repr(C)]
struct Property {
    name: Str,
    format: c_int,
    data: *const c_void,
}
#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

/// Lo que libmpv comunica a la interfaz.
#[derive(Debug)]
pub enum Msg {
    Property(String, Option<String>),
    Loaded,
    Failed(String),
}

pub struct Mpv {
    api: Api,
    h: H,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
// La API cliente de libmpv se puede llamar desde cualquier hilo.
unsafe impl Send for Mpv {}

struct Handle(H);
unsafe impl Send for Handle {}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}
unsafe fn text(p: Str) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

impl Mpv {
    #[allow(clippy::missing_transmute_annotations)]
    pub fn load(dll: &Path) -> Result<Mpv, String> {
        let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            let m = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH)
                .map_err(|e| format!("No se pudo cargar {}: {}", dll.display(), e.message()))?;
            macro_rules! f {
                ($n:literal) => {{
                    let name: PCSTR = s!($n);
                    std::mem::transmute(
                        GetProcAddress(m, name)
                            .ok_or(concat!("libmpv no tiene la función ", $n))?,
                    )
                }};
            }
            let api = Api {
                create: f!("mpv_create"),
                initialize: f!("mpv_initialize"),
                destroy: f!("mpv_terminate_destroy"),
                set_option: f!("mpv_set_option_string"),
                set: f!("mpv_set_property_string"),
                get: f!("mpv_get_property_string"),
                free: f!("mpv_free"),
                command: f!("mpv_command"),
                observe: f!("mpv_observe_property"),
                wait: f!("mpv_wait_event"),
                wakeup: f!("mpv_wakeup"),
                error: f!("mpv_error_string"),
            };
            let h = (api.create)();
            if h.is_null() {
                return Err("No se pudo iniciar libmpv.".into());
            }
            Ok(Mpv {
                api,
                h,
                stop: Default::default(),
                thread: None,
            })
        }
    }

    pub fn option(&self, name: &str, value: &str) -> i32 {
        unsafe { (self.api.set_option)(self.h, c(name).as_ptr(), c(value).as_ptr()) }
    }

    pub fn start(
        &mut self,
        observe: &[&str],
        on: impl Fn(Msg) + Send + 'static,
    ) -> Result<(), String> {
        let api = self.api;
        unsafe {
            let r = (api.initialize)(self.h);
            if r < 0 {
                return Err(format!("libmpv: {}", text((api.error)(r))));
            }
            for n in observe {
                (api.observe)(self.h, 0, c(n).as_ptr(), 1);
            }
        }
        let (h, stop) = (Handle(self.h), self.stop.clone());
        self.thread = Some(std::thread::spawn(move || {
            let h = h;
            while !stop.load(std::sync::atomic::Ordering::Acquire) {
                // libmpv garantiza que el evento vive hasta la siguiente llamada.
                unsafe {
                    let e = &*(api.wait)(h.0, -1.0);
                    match e.id {
                        1 => return,
                        7 => {
                            let end = &*(e.data as *const EndFile);
                            if end.reason == 4 {
                                on(Msg::Failed(text((api.error)(end.error))))
                            }
                        }
                        8 => on(Msg::Loaded),
                        22 => {
                            let p = &*(e.data as *const Property);
                            on(Msg::Property(
                                text(p.name),
                                (p.format == 1).then(|| text(*(p.data as *const Str))),
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }));
        Ok(())
    }

    pub fn set(&self, name: &str, value: &str) -> i32 {
        unsafe { (self.api.set)(self.h, c(name).as_ptr(), c(value).as_ptr()) }
    }
    pub fn flag(&self, name: &str, on: bool) -> i32 {
        self.set(name, if on { "yes" } else { "no" })
    }
    pub fn get(&self, name: &str) -> Option<String> {
        unsafe {
            let p = (self.api.get)(self.h, c(name).as_ptr());
            if p.is_null() {
                return None;
            }
            let s = text(p);
            (self.api.free)(p as _);
            Some(s)
        }
    }
    pub fn number(&self, name: &str) -> f64 {
        self.get(name).and_then(|v| v.parse().ok()).unwrap_or(0.0)
    }
    pub fn command(&self, args: &[&str]) -> i32 {
        let owned: Vec<CString> = args.iter().map(|a| c(a)).collect();
        let mut p: Vec<Str> = owned.iter().map(|a| a.as_ptr()).collect();
        p.push(std::ptr::null());
        unsafe { (self.api.command)(self.h, p.as_ptr()) }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        unsafe {
            (self.api.wakeup)(self.h);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            (self.api.destroy)(self.h);
        }
    }
}
