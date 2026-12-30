//! Asociación de archivos de video con VibePlayer, solo para el usuario actual.
//!
//! Desde Windows 8 la app predeterminada la confirma siempre la persona en Configuración: aquí se registran
//! los formatos y se abre esa página. Si un formato aún no tiene app elegida, queda asociado al momento.
use crate::player::VIDEO;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::{
    Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
    Registry::*,
};
use windows::Win32::UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL};

const ID: &str = "VibePlayer.Archivo";

/// `VIBEPLAYER_REGISTRO` lleva las escrituras a otra clave, para las pruebas.
fn root() -> String {
    std::env::var("VIBEPLAYER_REGISTRO").unwrap_or("Software".into())
}
fn path(p: &str) -> HSTRING {
    HSTRING::from(format!("{}\\{p}", root()))
}

fn set(key: &str, name: &str, value: &str) -> bool {
    let v: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &path(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(v.as_ptr() as _),
            v.len() as u32 * 2,
        )
    }
    .is_ok()
}
pub fn get(key: &str, name: &str) -> Option<String> {
    let (mut b, mut n) = ([0u16; 512], 1024u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &path(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(b.as_mut_ptr() as _),
            Some(&mut n),
        )
    }
    .is_ok()
    .then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}
fn delete(key: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &path(key), &HSTRING::from(name));
    }
}

/// Registra VibePlayer para los formatos elegidos y lo retira de los demás.
pub fn register(chosen: &[String]) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = exe.to_string_lossy();
    let class = format!("Classes\\{ID}");
    let mut ok = set(&class, "", "Video o audio")
        && set(&format!("{class}\\DefaultIcon"), "", &format!("{exe},0"))
        && set(
            &format!("{class}\\shell\\open\\command"),
            "",
            &format!("\"{exe}\" \"%1\""),
        )
        && set("VibePlayer\\Capabilities", "ApplicationName", "VibePlayer")
        && set(
            "VibePlayer\\Capabilities",
            "ApplicationDescription",
            "Reproductor de video minimalista",
        )
        && set(
            "RegisteredApplications",
            "VibePlayer",
            &format!("{}\\VibePlayer\\Capabilities", root()),
        );
    for e in VIDEO {
        let (ext, key) = (format!(".{e}"), format!("Classes\\.{e}"));
        let now = get(&key, "").unwrap_or_default();
        if chosen.iter().any(|c| c == e) {
            ok &= set("VibePlayer\\Capabilities\\FileAssociations", &ext, ID)
                && set(&format!("{key}\\OpenWithProgids"), ID, "");
            if now != ID {
                ok &= set("VibePlayer\\Anterior", &ext, &now) && set(&key, "", ID)
            }
        } else {
            delete("VibePlayer\\Capabilities\\FileAssociations", &ext);
            if now == ID {
                match get("VibePlayer\\Anterior", &ext).filter(|p| !p.is_empty()) {
                    Some(p) => {
                        set(&key, "", &p);
                    }
                    None => delete(&key, ""),
                }
            }
        }
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) }
    ok
}

/// Abre la página de VibePlayer en Configuración de Windows, donde se confirma.
pub fn open_settings() {
    if std::env::var_os("VIBEPLAYER_REGISTRO").is_some() {
        return;
    }
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:defaultapps?registeredAppUser=VibePlayer"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Qué formatos se abren hoy con VibePlayer, en el orden de `VIDEO`.
pub fn current() -> Vec<bool> {
    let api: Option<IApplicationAssociationRegistration> = unsafe {
        CoCreateInstance(
            &ApplicationAssociationRegistration,
            None,
            CLSCTX_INPROC_SERVER,
        )
    }
    .ok();
    VIDEO
        .iter()
        .map(|e| {
            api.as_ref().is_some_and(|a| unsafe {
                a.QueryCurrentDefault(
                    &HSTRING::from(format!(".{e}")),
                    AT_FILEEXTENSION,
                    AL_EFFECTIVE,
                )
                .is_ok_and(|p| {
                    let mine = p.to_string().is_ok_and(|s| {
                        s == ID || s.eq_ignore_ascii_case("Applications\\VibePlayer.exe")
                    });
                    CoTaskMemFree(Some(p.0 as _));
                    mine
                })
            })
        })
        .collect()
}
