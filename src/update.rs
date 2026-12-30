//! Actualizaciones desde las versiones publicadas en GitHub.
//!
//! El instalador se descarga por HTTPS y solo se usa si su huella SHA-256 coincide con la que publica GitHub.
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::{
    Networking::WinHttp::*,
    Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE},
};

const LATEST: &str = "https://api.github.com/repos/SPxMM3R1/VibePlayer/releases/latest";
const DOWNLOADS: &str = "https://github.com/SPxMM3R1/VibePlayer/releases/download/";
pub const PAGE: &str = "https://github.com/SPxMM3R1/VibePlayer/releases/latest";
const INSTALLER: &str = "VibePlayer-instalador.exe";
const EVERY: Duration = Duration::from_secs(12 * 3600);

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Idle,
    Checking,
    Latest,
    Failed,
    /// Descargada y verificada: se instala al cerrar.
    Ready(String, PathBuf),
    /// Hay una versión nueva, pero esta copia no se instaló con el instalador.
    Available(String),
}

/// `VIBEPLAYER_VERSION` permite probar una actualización.
pub fn version() -> String {
    std::env::var("VIBEPLAYER_VERSION").unwrap_or(env!("CARGO_PKG_VERSION").into())
}
/// El desinstalador solo existe en las copias instaladas.
pub fn installed() -> bool {
    std::env::current_exe().is_ok_and(|e| e.with_file_name("unins000.exe").exists())
}

fn numbers(v: &str) -> Option<[u32; 3]> {
    let mut p = v.trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let r = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(r)
}
fn newer(a: &str, b: &str) -> bool {
    matches!((numbers(a), numbers(b)), (Some(a), Some(b)) if a > b)
}

struct Release {
    version: String,
    url: String,
    sha256: String,
}
fn parse(json: &[u8]) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    numbers(&version)?;
    let a = v["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == INSTALLER)?;
    let (url, sha256) = (
        a["browser_download_url"].as_str()?,
        a["digest"]
            .as_str()?
            .strip_prefix("sha256:")?
            .to_lowercase(),
    );
    (url.starts_with(DOWNLOADS) && sha256.len() == 64).then(|| Release {
        version,
        url: url.into(),
        sha256,
    })
}

struct Net(*mut core::ffi::c_void);
impl Drop for Net {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn get(url: &str, max: usize) -> Option<Vec<u8>> {
    let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
    let ok = |h: *mut core::ffi::c_void| (!h.is_null()).then_some(Net(h));
    unsafe {
        let s = ok(WinHttpOpen(
            w!("VibePlayer"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(s.0, 10000, 10000, 15000, 30000).ok()?;
        let c = ok(WinHttpConnect(s.0, &HSTRING::from(host), 443, 0))?;
        // WINHTTP_FLAG_SECURE valida el certificado; las redirecciones a http se rechazan por defecto.
        let r = ok(WinHttpOpenRequest(
            c.0,
            w!("GET"),
            &HSTRING::from(format!("/{path}")),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).ok()?;
        let (mut code, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut code as *mut _ as _),
            &mut len,
            std::ptr::null_mut(),
        )
        .ok()?;
        if code != 200 {
            return None;
        }
        let (mut out, mut buf) = (Vec::new(), vec![0u8; 1 << 16]);
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n).ok()?;
            if n == 0 {
                return Some(out);
            }
            out.extend_from_slice(&buf[..n as usize]);
            if out.len() > max {
                return None;
            }
        }
    }
}

fn sha256(data: &[u8]) -> String {
    let mut h = [0u8; 32];
    if unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut h) }.is_err() {
        return String::new();
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn folder() -> PathBuf {
    match std::env::var_os("VIBEPLAYER_DATA").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("VibePlayer")
        }
    }
    .join("actualizaciones")
}

/// Busca una versión nueva y, si la app está instalada, la descarga. Tarda: va en otro hilo.
pub fn check(manual: bool) -> Status {
    let dir = folder();
    let mark = dir.join("al-dia");
    if !manual
        && mark
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|e| e < EVERY))
    {
        return Status::Idle;
    }
    let Some(r) = get(LATEST, 4 << 20).as_deref().and_then(parse) else {
        return Status::Failed;
    };
    let _ = std::fs::create_dir_all(&dir);
    if !newer(&r.version, &version()) {
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if f.path().extension().is_some_and(|e| e == "exe") {
                let _ = std::fs::remove_file(f.path());
            }
        }
        let _ = std::fs::write(mark, "");
        return Status::Latest;
    }
    if !installed() {
        return Status::Available(r.version);
    }
    let file = dir.join(format!("VibePlayer-{}.exe", r.version));
    if std::fs::read(&file).is_ok_and(|d| sha256(&d) == r.sha256) {
        return Status::Ready(r.version, file);
    }
    match get(&r.url, 400 << 20) {
        Some(d) if sha256(&d) == r.sha256 && std::fs::write(&file, &d).is_ok() => {
            Status::Ready(r.version, file)
        }
        _ => Status::Failed,
    }
}

/// Lanza el instalador sin ventanas; este espera a que la app termine de cerrarse.
pub fn install(file: &Path, restart: bool) -> bool {
    let mut c = Command::new(file);
    c.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
        .env_remove("VIBEPLAYER_VERSION");
    if restart {
        c.arg("/REINICIAR=1");
    }
    c.spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("0.0.10", "0.0.9") && newer("v1.0.0", "0.9.9"));
        assert!(
            newer("0.0.11", "0.0.10") && newer("0.1.00", "0.0.99") && newer("1.0.00", "0.9.99")
        );
        assert!(
            !newer("0.0.4", "0.0.4")
                && !newer("0.0.3", "0.0.4")
                && !newer("libmpv", "0.0.1")
                && !newer("1.0.0.1", "0.0.1")
        );
    }
    #[test]
    fn formato_version() {
        let v = env!("CARGO_PKG_VERSION");
        let p: Vec<&str> = v.split('.').collect();
        assert_eq!(p.len(), 3, "la versión debe ser x.x.xx: {v}");
        assert!(
            p[0].len() == 1 && p[0].bytes().all(|b| b.is_ascii_digit()),
            "el primer número debe tener un dígito: {v}"
        );
        assert!(
            p[1].len() == 1 && p[1].bytes().all(|b| b.is_ascii_digit()),
            "el segundo número debe tener un dígito: {v}"
        );
        assert!(
            p[2].len() == 2 && p[2].bytes().all(|b| b.is_ascii_digit()),
            "el tercer número debe tener dos dígitos: {v}"
        );
    }
    #[test]
    fn hash() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        )
    }
    #[test]
    fn release() {
        let j = |url: &str, digest: &str| {
            format!(
                r#"{{"tag_name":"v0.0.5","assets":[{{"name":"otro.zip"}},{{"name":"{INSTALLER}","browser_download_url":"{url}","digest":{digest}}}]}}"#
            )
        };
        let (good, sum) = (
            format!("{DOWNLOADS}v0.0.5/{INSTALLER}"),
            format!("\"sha256:{}\"", "A".repeat(64)),
        );
        assert_eq!(
            parse(j(&good, &sum).as_bytes()).map(|r| (r.version, r.sha256)),
            Some(("0.0.5".into(), "a".repeat(64)))
        );
        assert!(
            parse(j("https://example.com/x.exe", &sum).as_bytes()).is_none(),
            "otro sitio"
        );
        assert!(parse(j(&good, "null").as_bytes()).is_none(), "sin huella");
    }
}
