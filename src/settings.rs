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
    /// Activa el motor de calidad experimental y sustituye el menú y el panel de Mejoras.
    pub experimental: bool,
    /// Si ya se trasladaron las mejoras clásicas al modo experimental la primera vez.
    pub exp_migrated: bool,
    pub exp_scale: u8,
    pub exp_detail: u8,
    pub exp_light: u8,
    pub exp_motion: u8,
    pub exp_hdr: u8,
    pub exp_deband: u8,
    pub exp_grain: u8,
    pub exp_audio: u8,
    pub exp_perf_guard: bool,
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
            experimental: false,
            exp_migrated: false,
            exp_scale: 0,
            exp_detail: 0,
            exp_light: 0,
            exp_motion: 0,
            exp_hdr: 0,
            exp_deband: 0,
            exp_grain: 0,
            exp_audio: 0,
            exp_perf_guard: true,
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

/// Perfiles del modo experimental, de menor a mayor procesado.
pub const EXP_PROFILES: [&str; 5] = ["Natural", "Cine", "Deporte", "Anime", "Noche"];
/// Valores de cada perfil en el orden de `ExpField`: escalado, detalle, luz, movimiento, HDR,
/// deband, grano y audio.
pub const EXP_PRESETS: [[u8; 8]; 5] = [
    [0, 0, 0, 0, 0, 0, 0, 0],
    [1, 2, 1, 1, 1, 1, 1, 1],
    [1, 2, 0, 3, 1, 1, 0, 1],
    [2, 3, 1, 1, 1, 3, 0, 2],
    [1, 1, 2, 1, 1, 1, 1, 3],
];
/// Orden en el que la protección de rendimiento reduce las mejoras activas.
pub const EXP_PERF_ORDER: [ExpField; 5] = [
    ExpField::Detail,
    ExpField::Scale,
    ExpField::Motion,
    ExpField::Deband,
    ExpField::Grain,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExpField {
    Scale,
    Detail,
    Light,
    Motion,
    Hdr,
    Deband,
    Grain,
    Audio,
}

impl ExpField {
    pub const ALL: [ExpField; 8] = [
        ExpField::Scale,
        ExpField::Detail,
        ExpField::Light,
        ExpField::Motion,
        ExpField::Hdr,
        ExpField::Deband,
        ExpField::Grain,
        ExpField::Audio,
    ];
    pub fn index(self) -> usize {
        match self {
            ExpField::Scale => 0,
            ExpField::Detail => 1,
            ExpField::Light => 2,
            ExpField::Motion => 3,
            ExpField::Hdr => 4,
            ExpField::Deband => 5,
            ExpField::Grain => 6,
            ExpField::Audio => 7,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ExpField::Scale => "Escalado",
            ExpField::Detail => "Detalle",
            ExpField::Light => "Luz",
            ExpField::Motion => "Movimiento",
            ExpField::Hdr => "HDR",
            ExpField::Deband => "Deband",
            ExpField::Grain => "Grano",
            ExpField::Audio => "Procesamiento",
        }
    }
    /// Sustantivo corto para avisos («detalle reducido», etc.).
    pub fn noun(self) -> &'static str {
        match self {
            ExpField::Scale => "escalado",
            ExpField::Detail => "detalle",
            ExpField::Light => "luz",
            ExpField::Motion => "movimiento",
            ExpField::Hdr => "HDR",
            ExpField::Deband => "deband",
            ExpField::Grain => "grano",
            ExpField::Audio => "audio",
        }
    }
    pub fn options(self) -> &'static [&'static str] {
        match self {
            ExpField::Scale => &["Apagado", "Auto", "FSR"],
            ExpField::Detail => &["Apagado", "Suave", "Normal", "Fuerte"],
            ExpField::Light => &["Apagado", "Suave", "Noche"],
            ExpField::Motion => &["Apagado", "Auto", "Suave", "Intenso"],
            ExpField::Hdr => &["Apagado", "Auto", "Suave", "Normal"],
            ExpField::Deband => &["Apagado", "Auto", "Suave", "Fuerte"],
            ExpField::Grain => &["Apagado", "Suave", "Fuerte"],
            ExpField::Audio => &["Apagado", "Igualar", "Voces", "Noche"],
        }
    }
}

impl Settings {
    pub fn exp_values(&self) -> [u8; 8] {
        [
            self.exp_scale,
            self.exp_detail,
            self.exp_light,
            self.exp_motion,
            self.exp_hdr,
            self.exp_deband,
            self.exp_grain,
            self.exp_audio,
        ]
    }
    pub fn set_exp_values(&mut self, v: [u8; 8]) {
        self.exp_scale = v[0];
        self.exp_detail = v[1];
        self.exp_light = v[2];
        self.exp_motion = v[3];
        self.exp_hdr = v[4];
        self.exp_deband = v[5];
        self.exp_grain = v[6];
        self.exp_audio = v[7];
    }
    /// Perfil que coincide exactamente con los ajustes actuales, si lo hay.
    pub fn exp_profile(&self) -> Option<usize> {
        let v = self.exp_values();
        EXP_PRESETS.iter().position(|p| *p == v)
    }
    pub fn exp_profile_name(&self) -> &'static str {
        self.exp_profile()
            .map_or("Personalizado", |i| EXP_PROFILES[i])
    }
    pub fn set_exp_profile(&mut self, i: usize) {
        if let Some(p) = EXP_PRESETS.get(i) {
            self.set_exp_values(*p);
        }
    }
    pub fn exp_get(&self, f: ExpField) -> u8 {
        self.exp_values()[f.index()]
    }
    pub fn exp_set(&mut self, f: ExpField, v: u8) {
        let mut x = self.exp_values();
        x[f.index()] = v.min(f.options().len().saturating_sub(1) as u8);
        self.set_exp_values(x);
    }
    /// Traslada por primera vez las cinco mejoras clásicas a sus equivalentes experimentales.
    pub fn migrate_legacy_exp(&mut self) {
        self.set_exp_values([
            0,
            if self.detail { 2 } else { 0 },
            if self.light { 1 } else { 0 },
            if self.smooth { 1 } else { 0 },
            if self.auto_hdr { 1 } else { 0 },
            0,
            0,
            if self.audio_boost { 1 } else { 0 },
        ]);
        self.exp_migrated = true;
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

    #[test]
    fn experimental_defaults_and_profiles() {
        let mut s = Settings::default();
        assert!(!s.experimental && s.exp_perf_guard);
        assert_eq!(s.exp_values(), [0; 8]);
        assert_eq!(s.exp_profile(), Some(0));
        let old: Settings =
            serde_json::from_str(r#"{"AutoHdr":true,"Detail":true,"AudioBoost":true}"#).unwrap();
        assert!(!old.experimental && !old.exp_migrated && old.exp_perf_guard);
        for (i, profile) in EXP_PROFILES.iter().enumerate() {
            s.set_exp_profile(i);
            assert_eq!(s.exp_values(), EXP_PRESETS[i]);
            assert_eq!(s.exp_profile(), Some(i));
            assert_eq!(s.exp_profile_name(), *profile);
        }
        s.exp_set(ExpField::Detail, 99);
        assert_eq!(s.exp_get(ExpField::Detail), 3);
        assert_eq!(s.exp_profile(), None);
    }

    #[test]
    fn legacy_migration() {
        let mut s = Settings {
            detail: true,
            light: true,
            smooth: true,
            auto_hdr: true,
            audio_boost: true,
            ..Settings::default()
        };
        s.migrate_legacy_exp();
        assert_eq!(s.exp_values(), [0, 2, 1, 1, 1, 0, 0, 1]);
        assert!(s.exp_migrated);
        // Los ajustes clásicos no se tocan.
        assert!(s.detail && s.light && s.smooth && s.auto_hdr && s.audio_boost);
        // Una segunda activación no vuelve a migrar ni pisa lo elegido después.
        s.set_exp_profile(2);
        s.exp_migrated = true;
        assert_eq!(s.exp_profile(), Some(2));
    }
}
