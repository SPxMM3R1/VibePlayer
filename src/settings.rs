//! Ajustes guardados en %APPDATA%\VibePlayer\settings.json, con el mismo formato que la versión 0.0.1.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const FONTS: [&str; 7] = [
    "Google Sans",
    "Segoe UI Variable (WinUI)",
    "Inter",
    "Geist",
    "Manrope",
    "Figtree",
    "DM Sans",
];

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    pub ui_font: String,
    pub on_top: bool,
    pub app_fullscreen: bool,
    pub auto_next: bool,
    pub resume: bool,
    pub play_fullscreen: bool,
    pub exact_seek: bool,
    pub step: String,
    pub capture_folder: String,
    pub decoder: String,
    /// Casilla de las versiones 0.0.1 a 0.0.4; solo se lee para conservar lo elegido.
    #[serde(skip_serializing)]
    pub hardware: bool,
    pub deinterlace: String,
    pub aspect: String,
    pub channels: String,
    pub bitstream: bool,
    pub audio_delay: i32,
    pub sub_font: String,
    pub sub_size: String,
    pub sub_color: String,
    pub sub_codepage: String,
    pub sub_auto: bool,
    pub sub_delay: i32,
    pub smooth: bool,
    pub detail: bool,
    pub light: bool,
    pub audio_boost: bool,
    pub auto_hdr: bool,
    pub auto_update: bool,
    pub volume: f64,
    /// Tamaño de la ventana en unidades lógicas.
    pub window_width: f32,
    pub window_height: f32,
    pub maximized: bool,
    /// Formatos que se asocian con VibePlayer.
    pub video_types: Vec<String>,
    /// Últimas direcciones abiertas, de la más reciente a la más antigua.
    pub recent_urls: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let s = String::from;
        Settings {
            ui_font: s(FONTS[0]),
            on_top: false,
            app_fullscreen: false,
            auto_next: false,
            resume: false,
            play_fullscreen: false,
            exact_seek: false,
            step: s("10 s"),
            capture_folder: crate::win::pictures(),
            decoder: s("Automático"),
            hardware: true,
            deinterlace: s("Auto"),
            aspect: s("Original"),
            channels: s("Automático"),
            bitstream: false,
            audio_delay: 0,
            sub_font: s("Agency FB"),
            sub_size: s("Normal"),
            sub_color: s("Amarillo"),
            sub_codepage: s("Automática"),
            sub_auto: true,
            sub_delay: 0,
            smooth: false,
            detail: false,
            light: false,
            audio_boost: false,
            auto_hdr: false,
            auto_update: true,
            volume: 70.0,
            window_width: 960.0,
            window_height: 540.0,
            maximized: false,
            video_types: crate::player::VIDEO.iter().map(|e| e.to_string()).collect(),
            recent_urls: vec![],
        }
    }
}

/// `VIBEPLAYER_DATA` permite usar otra carpeta, por ejemplo en pruebas.
pub fn folder() -> PathBuf {
    match std::env::var_os("VIBEPLAYER_DATA").filter(|v| !v.is_empty()) {
        Some(v) => v.into(),
        None => PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("VibePlayer"),
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = std::fs::read_to_string(folder().join("settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        if !std::mem::replace(&mut s.hardware, true) {
            s.decoder = "Procesador".into()
        }
        s
    }
    pub fn save(&self) {
        let dir = folder();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(dir.join("settings.json"), t);
        }
    }
    pub fn step_seconds(&self) -> f64 {
        self.step
            .split(' ')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_checkbox() {
        let read = |t: &str| {
            let d = std::env::temp_dir().join(format!("vibeplayer-ajustes-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("settings.json"), t).unwrap();
            std::env::set_var("VIBEPLAYER_DATA", &d);
            let s = Settings::load();
            let _ = std::fs::remove_dir_all(d);
            s
        };
        assert_eq!(read(r#"{"Hardware":false}"#).decoder, "Procesador");
        assert_eq!(read(r#"{"Hardware":true}"#).decoder, "Automático");
        assert_eq!(read(r#"{"Decoder":"D3D11VA"}"#).decoder, "D3D11VA");
    }
}
