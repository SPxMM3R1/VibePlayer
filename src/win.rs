//! Utilidades de Windows: rutas, diálogos y fondo Mica.
use std::path::PathBuf;
use windows::core::{Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::System::{
    Com::*, DataExchange::*, Memory::*, Ole::CF_UNICODETEXT, SystemInformation::GetLocalTime,
};
use windows::Win32::UI::{
    Controls::MARGINS,
    Shell::{Common::COMDLG_FILTERSPEC, *},
    WindowsAndMessaging::*,
};

/// Carpeta con libmpv, fuentes y shaders: la del programa, salvo que `VIBEPLAYER_BASE` diga otra.
pub fn base() -> PathBuf {
    if let Some(b) = std::env::var_os("VIBEPLAYER_BASE") {
        return b.into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Into::into))
        .unwrap_or_default()
}

/// Frecuencia vertical actual del monitor, en Hz. Devuelve 0 si Windows no la informa.
pub fn display_hz() -> f64 {
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok =
        unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() };
    if ok && dm.dmDisplayFrequency > 1 {
        dm.dmDisplayFrequency as f64
    } else {
        0.0
    }
}
unsafe fn take(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}
pub fn pictures() -> String {
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None)
            .map(|p| take(p))
            .unwrap_or_default()
    }
}
pub fn timestamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}.{:02}.{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}
/// Duración de un video en segundos, según las propiedades que muestra el Explorador.
pub fn video_length(path: &str) -> Option<f64> {
    use windows::core::GUID;
    const DURATION: PropertiesSystem::PROPERTYKEY = PropertiesSystem::PROPERTYKEY {
        fmtid: GUID::from_u128(0x64440490_4C8B_11D1_8B70_080036B11A03),
        pid: 3,
    };
    let item: IShellItem2 =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    unsafe { item.GetUInt64(&DURATION) }
        .ok()
        .map(|t| t as f64 / 1e7)
}
/// Orden natural, como el Explorador: "2" va antes que "10".
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    unsafe { StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) }.cmp(&0)
}

#[derive(Clone, Copy)]
pub enum Backdrop {
    None = 1,
    Mica = 2,
}

pub fn decorate(h: HWND, kind: Backdrop) {
    let set = |a: i32, v: i32| unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWINDOWATTRIBUTE(a), &v as *const _ as _, 4);
    };
    set(20, 1); // modo oscuro
    set(33, 1); // esquinas cuadradas
    set(34, 0xFFFFFFFEu32 as i32); // sin la línea clara que Windows dibuja en el borde
    if matches!(kind, Backdrop::None) {
        return;
    }
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(
            h,
            &MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            },
        );
        set(38, kind as i32);
        // El efecto se apaga en ventanas sin foco; aquí se enciende desde el principio.
        SendMessageW(h, WM_NCACTIVATE, WPARAM(1), LPARAM(-1));
    }
}

/// (pantalla completa, área de trabajo) del monitor donde está la ventana.
pub fn monitor(h: HWND) -> (RECT, RECT) {
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
    }
    (m.rcMonitor, m.rcWork)
}
pub fn window_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}
pub fn client(h: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut r);
    }
    (r.right, r.bottom)
}
pub fn error(text: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            windows::core::w!("VibePlayer"),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Texto Unicode del portapapeles, si lo hay.
pub fn clipboard() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let out = GetClipboardData(CF_UNICODETEXT.0 as u32)
            .ok()
            .and_then(|h| {
                let hg = HGLOBAL(h.0);
                let p = GlobalLock(hg);
                if p.is_null() {
                    return None;
                }
                let len = GlobalSize(hg) / 2;
                let units = std::slice::from_raw_parts(p as *const u16, len);
                let n = units.iter().position(|&c| c == 0).unwrap_or(len);
                let s = String::from_utf16_lossy(&units[..n]);
                let _ = GlobalUnlock(hg);
                Some(s)
            });
        let _ = CloseClipboard();
        out
    }
}

/// Guarda texto Unicode en el portapapeles.
pub fn set_clipboard(text: &str) {
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let p = GlobalLock(h);
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p as *mut u16, wide.len());
                let _ = GlobalUnlock(h);
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(h.0));
            }
        }
        let _ = CloseClipboard();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Open,
    Add,
    Subtitle,
    Folder,
}

/// Diálogo de Windows para elegir archivos o carpeta. Bloquea hasta que se cierra.
pub fn ask(owner: HWND, what: Ask) -> Vec<String> {
    unsafe { ask_inner(owner, what) }.unwrap_or_default()
}
unsafe fn ask_inner(owner: HWND, what: Ask) -> Result<Vec<String>> {
    let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    let glob = |l: &[&str]| {
        HSTRING::from(
            l.iter()
                .map(|e| format!("*.{e}"))
                .collect::<Vec<_>>()
                .join(";"),
        )
    };
    let (title, name, pattern) = match what {
        Ask::Subtitle => (
            "Cargar subtítulos",
            "Subtítulos",
            glob(&crate::player::SUBTITLES),
        ),
        Ask::Add => (
            "Agregar a la lista",
            "Video y audio",
            glob(&crate::player::EXTENSIONS),
        ),
        Ask::Folder => ("Carpeta de capturas", "", HSTRING::new()),
        Ask::Open => (
            "Abrir video",
            "Video y audio",
            glob(&crate::player::EXTENSIONS),
        ),
    };
    d.SetTitle(&HSTRING::from(title))?;
    let mut o = d.GetOptions()? | FOS_FORCEFILESYSTEM;
    let (name, all, any) = (
        HSTRING::from(name),
        HSTRING::from("Todos los archivos"),
        HSTRING::from("*.*"),
    );
    if what == Ask::Folder {
        o |= FOS_PICKFOLDERS
    } else {
        d.SetFileTypes(&[
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(pattern.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(all.as_ptr()),
                pszSpec: PCWSTR(any.as_ptr()),
            },
        ])?;
        if what != Ask::Subtitle {
            o |= FOS_ALLOWMULTISELECT
        }
    }
    d.SetOptions(o)?;
    d.Show(owner)?;
    let r = d.GetResults()?;
    (0..r.GetCount()?)
        .map(|i| Ok(take(r.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?)))
        .collect()
}

pub fn dropped(d: HDROP) -> Vec<String> {
    unsafe {
        let v = (0..DragQueryFileW(d, u32::MAX, None))
            .map(|i| {
                let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                let n = DragQueryFileW(d, i, Some(&mut b)) as usize;
                String::from_utf16_lossy(&b[..n])
            })
            .collect();
        DragFinish(d);
        v
    }
}

/// Icono de la aplicación, tomado del .ico incluido en el programa.
pub fn app_icon(size: i32) -> HICON {
    const ICO: &[u8] = include_bytes!("../recursos/VibePlayer.ico");
    let n = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
    let best = (0..n)
        .map(|i| &ICO[6 + i * 16..22 + i * 16])
        .min_by_key(|e| {
            let w = if e[0] == 0 { 256 } else { e[0] as i32 };
            if w >= size {
                w - size
            } else {
                1000 - w
            }
        });
    let Some(e) = best else {
        return HICON::default();
    };
    let at = |i: usize| u32::from_le_bytes([e[i], e[i + 1], e[i + 2], e[i + 3]]) as usize;
    unsafe {
        CreateIconFromResourceEx(
            &ICO[at(12)..at(12) + at(8)],
            true,
            0x30000,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
        .unwrap_or_default()
    }
}
