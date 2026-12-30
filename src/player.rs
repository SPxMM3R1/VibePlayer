//! Estado y órdenes de reproducción.
use crate::{
    mpv::{Mpv, Msg},
    settings::{self, Settings},
    win,
};
use std::path::{Path, PathBuf};

pub const EXTENSIONS: [&str; 24] = [
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "webm", "ts", "m2ts", "mts", "mpg", "mpeg", "flv",
    "ogv", "vob", "3gp", "divx", "mp3", "flac", "m4a", "ogg", "opus", "wav", "aac",
];
/// Solo video, para asociar archivos.
pub const VIDEO: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "webm", "ts", "m2ts", "mts", "mpg", "mpeg", "flv",
    "ogv", "vob", "3gp", "divx",
];
pub const SUBTITLES: [&str; 6] = ["srt", "ass", "ssa", "sub", "vtt", "sup"];
pub const OBSERVED: [&str; 9] = [
    "time-pos",
    "duration",
    "pause",
    "volume",
    "mute",
    "eof-reached",
    "sub-visibility",
    "loop-file",
    "video-params/gamma",
];

/// Decodificadores: nombre, opción de libmpv y salida que necesitan. NVDEC y Vulkan solo trabajan sin
/// copias con la salida Vulkan. Si el elegido no admite un formato, se usa otro de la tarjeta y, al final, el procesador.
pub const DECODERS: [(&str, &str, &str); 7] = [
    ("Automático", "auto-safe", "d3d11"),
    ("D3D11VA", "d3d11va,auto-safe", "d3d11"),
    ("NVDEC (NVIDIA)", "nvdec,auto-safe", "vulkan,d3d11"),
    ("Vulkan Video", "vulkan,auto-safe", "vulkan,d3d11"),
    ("D3D12VA (copia)", "d3d12va-copy,auto-safe", "d3d11"),
    ("DXVA2 (copia)", "dxva2-copy,auto-safe", "d3d11"),
    ("Procesador", "no", "d3d11"),
];

fn has(p: &str, list: &[&str]) -> bool {
    Path::new(p)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| list.contains(&e.to_ascii_lowercase().as_str()))
}
pub fn is_media(p: &str) -> bool {
    has(p, &EXTENSIONS)
}
pub fn is_url(p: &str) -> bool {
    p.contains("://")
}

/// Aviso breve en pantalla.
#[derive(Clone, PartialEq, Debug)]
pub enum Notice {
    Play,
    Pause,
    Shot,
    Text(String),
}

pub struct Track {
    pub kind: String,
    pub id: String,
    pub label: String,
    pub selected: bool,
}

pub struct Player {
    pub mpv: Option<Mpv>,
    pub settings: Settings,
    pub items: Vec<String>,
    pub index: Option<usize>,
    pub loaded: bool,
    pub paused: bool,
    pub ended: bool,
    pub looping: bool,
    pub muted: bool,
    pub subs: bool,
    pub time: f64,
    pub duration: f64,
    pub volume: f64,
    /// Curva de luz del video: "pq" y "hlg" son HDR. Vacía si aún no se conoce.
    pub gamma: String,
    pub notice: Option<Notice>,
    /// Se acaba de abrir un archivo.
    pub opened: bool,
}

/// Carga y arranca libmpv. Se ejecuta en otro hilo para que la ventana aparezca enseguida.
pub fn start_engine(
    window: isize,
    volume: f64,
    on: impl Fn(Msg) + Send + 'static,
) -> Result<Mpv, String> {
    let base = win::base();
    let mut m = Mpv::load(&base.join("libmpv-2.dll"))?;
    let (wid, vol) = (window.to_string(), (volume as i32).to_string());
    let later = settings::folder()
        .join("posiciones")
        .to_string_lossy()
        .into_owned();
    let fonts = base.join("fonts").to_string_lossy().into_owned();
    for (k, v) in [
        ("wid", wid.as_str()),
        ("config", "no"),
        ("terminal", "no"),
        ("idle", "yes"),
        ("force-window", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-cursor", "no"),
        ("vo", "gpu-next"),
        ("gpu-api", "d3d11"),
        ("keep-open", "yes"),
        ("deband", "yes"),
        ("ytdl", "no"),
        ("sub-fonts-dir", &fonts),
        ("sub-margin-y", "14"),
        ("sub-border-size", "2"),
        ("sub-shadow-offset", "1"),
        ("watch-later-dir", &later),
        ("watch-later-options", "start"),
        ("volume", &vol),
    ] {
        m.option(k, v);
    }
    m.start(&OBSERVED, on)?;
    Ok(m)
}

impl Player {
    pub fn new(settings: Settings) -> Self {
        Player {
            mpv: None,
            volume: settings.volume,
            settings,
            items: vec![],
            index: None,
            loaded: false,
            paused: false,
            ended: false,
            looping: false,
            muted: false,
            subs: true,
            time: 0.0,
            duration: 0.0,
            gamma: String::new(),
            notice: None,
            opened: false,
        }
    }

    pub fn ready(&mut self, m: Mpv) {
        self.mpv = Some(m);
        self.apply();
        if let Some(i) = self.index {
            self.go(i)
        }
    }

    pub(crate) fn set(&self, k: &str, v: &str) {
        if let Some(m) = &self.mpv {
            m.set(k, v);
        }
    }
    fn flag(&self, k: &str, v: bool) {
        if let Some(m) = &self.mpv {
            m.flag(k, v);
        }
    }
    fn cmd(&self, a: &[&str]) -> i32 {
        self.mpv.as_ref().map_or(-1, |m| m.command(a))
    }
    pub fn current(&self) -> Option<&str> {
        self.items.get(self.index?).map(|s| s.as_str())
    }
    pub fn name(&self) -> Option<String> {
        self.current().filter(|_| self.loaded).map(display)
    }

    /// Devuelve `true` si cambió algo que se ve.
    pub fn on(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Loaded => {
                self.loaded = true;
                self.ended = false;
                self.opened = true;
                self.flag("pause", false);
            }
            Msg::Failed(_) => {
                let text = if self.current().is_some_and(is_url) {
                    "No se pudo abrir el enlace"
                } else {
                    "No se pudo abrir el archivo"
                };
                self.loaded = false;
                self.notice = Some(Notice::Text(text.into()));
            }
            Msg::Property(name, v) => {
                let yes = v.as_deref() == Some("yes");
                let n = || {
                    v.as_deref()
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(0.0)
                };
                match name.as_str() {
                    "time-pos" => {
                        let old = self.time;
                        self.time = n();
                        return (old * 4.0).floor() != (self.time * 4.0).floor();
                    }
                    "duration" => self.duration = n(),
                    "pause" => self.paused = yes,
                    "volume" => self.volume = n(),
                    "mute" => self.muted = yes,
                    "sub-visibility" => self.subs = yes,
                    "loop-file" => {
                        self.looping = !matches!(v.as_deref(), None | Some("no") | Some("0"))
                    }
                    "video-params/gamma" => {
                        self.gamma = v.unwrap_or_default();
                        self.apply_hdr()
                    }
                    "eof-reached" => {
                        let next = self.index.map_or(0, |i| i + 1);
                        if yes && !self.ended && self.settings.auto_next && next < self.items.len()
                        {
                            self.go(next);
                        } else {
                            self.ended = yes;
                        }
                    }
                    _ => {}
                }
            }
        }
        true
    }

    /// Aplica los ajustes al motor.
    pub fn apply(&self) {
        let s = &self.settings;
        let (_, decoder, api) = *DECODERS
            .iter()
            .find(|d| d.0 == s.decoder)
            .unwrap_or(&DECODERS[0]);
        // Cambiar la salida reabre el video en pantalla: solo cuando hace falta.
        if self
            .mpv
            .as_ref()
            .and_then(|m| m.get("gpu-api"))
            .is_some_and(|a| a != api)
        {
            self.set("gpu-api", api)
        }
        self.set("hwdec", decoder);
        self.set(
            "deinterlace",
            if s.deinterlace == "Auto" {
                "auto"
            } else {
                "no"
            },
        );
        self.set(
            "video-aspect-override",
            if s.aspect == "Original" {
                "no"
            } else {
                &s.aspect
            },
        );
        self.set("hr-seek", if s.exact_seek { "yes" } else { "default" });
        self.flag("resume-playback", s.resume);
        self.set(
            "audio-channels",
            match s.channels.as_str() {
                "Estéreo" => "stereo",
                "5.1" => "5.1",
                "7.1" => "7.1",
                _ => "auto-safe",
            },
        );
        self.set(
            "audio-spdif",
            if s.bitstream {
                "ac3,eac3,dts-hd,truehd"
            } else {
                ""
            },
        );
        self.set("audio-delay", &(s.audio_delay as f64 / 1000.0).to_string());
        self.set("sub-font", &s.sub_font);
        self.set(
            "sub-font-size",
            match s.sub_size.as_str() {
                "Pequeño" => "38",
                "Grande" => "62",
                _ => "50",
            },
        );
        self.set(
            "sub-color",
            match s.sub_color.as_str() {
                "Blanco" => "#FFFFFF",
                "Celeste" => "#8FE3FF",
                _ => "#FFEE1F",
            },
        );
        self.set(
            "sub-codepage",
            match s.sub_codepage.as_str() {
                "UTF-8" => "utf-8",
                "Europa occidental" => "cp1252",
                _ => "auto",
            },
        );
        self.set("sub-auto", if s.sub_auto { "fuzzy" } else { "no" });
        self.set("sub-delay", &(s.sub_delay as f64 / 1000.0).to_string());
        self.set(
            "video-sync",
            if s.smooth {
                "display-resample"
            } else {
                "audio"
            },
        );
        self.set("tscale", "oversample");
        self.flag("interpolation", s.smooth);
        let shader = win::base()
            .join("shaders")
            .join("detalle.glsl")
            .to_string_lossy()
            .replace('\\', "/");
        self.set("glsl-shaders", if s.detail { &shader } else { "" });
        self.set("gamma", if s.light { "8" } else { "0" });
        self.set("contrast", if s.light { "4" } else { "0" });
        self.set(
            "af",
            if s.audio_boost && !s.bitstream {
                "lavfi=[dynaudnorm=f=250:g=15:m=6]"
            } else {
                ""
            },
        );
        self.apply_hdr();
    }

    pub fn is_hdr(&self) -> bool {
        matches!(self.gamma.as_str(), "pq" | "hlg")
    }
    /// La salida va en HDR: depende del monitor y de que Windows lo tenga activado.
    pub fn hdr_output(&self) -> bool {
        self.mpv
            .as_ref()
            .and_then(|m| m.get("video-target-params/gamma"))
            .is_some_and(|g| g == "pq")
    }
    /// Lleva el video normal (SDR) al brillo del monitor HDR. En un video que ya es HDR quemaría las luces.
    fn apply_hdr(&self) {
        let on = self.settings.auto_hdr && !self.gamma.is_empty() && !self.is_hdr();
        self.set("tone-mapping", if on { "bt.2446a" } else { "auto" });
        self.flag("inverse-tone-mapping", on);
    }

    /// Abre archivos, carpetas o una dirección. Con un solo archivo, la lista toma los videos de su carpeta.
    pub fn open(&mut self, paths: Vec<String>) {
        let (subs, rest): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .partition(|p| !is_url(p) && has(p, &SUBTITLES));
        let media: Vec<String> = rest
            .into_iter()
            .flat_map(|p| {
                if Path::new(&p).is_dir() {
                    in_folder(Path::new(&p))
                } else {
                    vec![p]
                }
            })
            .collect();
        if media.is_empty() {
            if self.loaded {
                for s in &subs {
                    self.add_subtitle(s)
                }
            }
            return;
        }
        let mut start = 0;
        self.items = if media.len() == 1 && Path::new(&media[0]).is_file() {
            let file = std::path::absolute(&media[0])
                .unwrap_or_else(|_| PathBuf::from(&media[0]))
                .to_string_lossy()
                .into_owned();
            let mut l = Path::new(&file).parent().map(in_folder).unwrap_or_default();
            start = l
                .iter()
                .position(|x| x.to_lowercase() == file.to_lowercase())
                .unwrap_or_else(|| {
                    l.insert(0, file);
                    0
                });
            l
        } else {
            media
        };
        self.go(start);
    }

    pub fn add(&mut self, files: Vec<String>) {
        self.items.extend(files.into_iter().filter(|f| is_media(f)));
        if !self.loaded && !self.items.is_empty() {
            self.go(self.index.unwrap_or(0))
        }
    }

    fn remember(&self) {
        if self.settings.resume && self.loaded && !self.ended && !self.current().is_some_and(is_url)
        {
            self.cmd(&["write-watch-later-config"]);
        }
    }

    pub fn go(&mut self, i: usize) {
        let Some(file) = self.items.get(i).cloned() else {
            return;
        };
        self.remember();
        (self.index, self.time, self.duration) = (Some(i), 0.0, 0.0);
        self.set("video-rotate", "0");
        self.cmd(&["loadfile", &file]);
    }
    pub fn has_next(&self) -> bool {
        self.index.is_some_and(|i| i + 1 < self.items.len())
    }
    pub fn next(&mut self) {
        if self.has_next() {
            self.go(self.index.unwrap() + 1)
        }
    }
    pub fn previous(&mut self) {
        if let Some(i) = self.index.filter(|i| *i > 0) {
            self.go(i - 1)
        }
    }

    pub fn toggle(&mut self) {
        if !self.loaded {
            if !self.items.is_empty() {
                self.go(self.index.unwrap_or(0))
            }
            return;
        }
        if self.ended {
            self.cmd(&["seek", "0", "absolute"]);
            self.flag("pause", false);
            self.notice = Some(Notice::Play);
            return;
        }
        self.flag("pause", !self.paused);
        self.notice = Some(if self.paused {
            Notice::Play
        } else {
            Notice::Pause
        });
    }
    pub fn stop(&mut self) {
        self.remember();
        self.cmd(&["stop"]);
        (self.loaded, self.ended, self.time, self.duration) = (false, false, 0.0, 0.0);
    }
    pub fn seek(&self, seconds: f64) {
        if self.loaded {
            self.cmd(&["seek", &seconds.to_string()]);
        }
    }
    pub fn seek_to(&mut self, seconds: f64, fast: bool) {
        if !self.loaded {
            return;
        }
        self.cmd(&[
            "seek",
            &format!("{seconds:.3}"),
            if fast {
                "absolute+keyframes"
            } else {
                "absolute+exact"
            },
        ]);
    }
    pub fn frame(&self) {
        if self.loaded {
            self.cmd(&["frame-step"]);
        }
    }
    pub fn set_volume(&mut self, v: f64) {
        self.volume = v.clamp(0.0, 100.0);
        self.set("volume", &self.volume.to_string());
        if self.muted && v > 0.0 {
            self.flag("mute", false)
        }
    }
    pub fn toggle_mute(&self) {
        self.flag("mute", !self.muted)
    }
    pub fn toggle_loop(&self) {
        self.set("loop-file", if self.looping { "no" } else { "inf" })
    }
    pub fn toggle_subs(&self) {
        self.flag("sub-visibility", !self.subs)
    }
    pub fn rotate(&self) {
        if let Some(m) = self.mpv.as_ref().filter(|_| self.loaded) {
            m.set(
                "video-rotate",
                &((m.number("video-rotate") as i32 + 90) % 360).to_string(),
            );
        }
    }
    pub fn add_subtitle(&self, file: &str) {
        self.cmd(&["sub-add", file, "select"]);
    }

    pub fn capture(&mut self) {
        if !self.loaded {
            return;
        }
        let dir = Path::new(&self.settings.capture_folder);
        let file = dir.join(format!("VibePlayer {}.png", win::timestamp()));
        let ok = dir.is_dir()
            && self.cmd(&["screenshot-to-file", &file.to_string_lossy(), "subtitles"]) >= 0;
        self.notice = Some(if ok {
            Notice::Shot
        } else {
            Notice::Text("No se pudo guardar la captura".into())
        });
    }

    pub fn tracks(&self) -> Vec<Track> {
        let Some(m) = &self.mpv else { return vec![] };
        (0..m.number("track-list/count") as usize)
            .map(|i| {
                let p = |k: &str| m.get(&format!("track-list/{i}/{k}")).unwrap_or_default();
                let id = p("id");
                let label = [p("lang"), p("title"), p("codec")]
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                Track {
                    kind: p("type"),
                    label: format!("{id}. {label}"),
                    id,
                    selected: p("selected") == "yes",
                }
            })
            .collect()
    }
    pub fn select(&self, kind: &str, id: &str) {
        self.set(
            match kind {
                "audio" => "aid",
                "sub" => "sid",
                _ => "vid",
            },
            id,
        )
    }
    pub fn chapters(&self) -> Vec<String> {
        let Some(m) = &self.mpv else { return vec![] };
        (0..m.number("chapter-list/count") as usize)
            .map(|i| {
                m.get(&format!("chapter-list/{i}/title"))
                    .filter(|t| !t.is_empty())
                    .unwrap_or(format!("Capítulo {}", i + 1))
            })
            .collect()
    }
    pub fn chapter(&self, i: usize) {
        self.set("chapter", &i.to_string())
    }

    pub fn details(&self) -> Vec<String> {
        let Some(m) = &self.mpv else { return vec![] };
        let g = |k: &str| m.get(k).filter(|v| !v.is_empty()).unwrap_or("—".into());
        let hw = m
            .get("hwdec-current")
            .filter(|v| !v.is_empty() && v != "no");
        vec![
            format!(
                "Video: {}, {} × {}, {} fps",
                g("video-format"),
                g("width"),
                g("height"),
                (m.number("container-fps") * 1000.0).round() / 1000.0
            ),
            format!(
                "Audio: {}, {} canales",
                g("audio-codec-name"),
                g("audio-params/channel-count")
            ),
            format!(
                "Decodificación: {}",
                hw.map_or("procesador".into(), |h| format!("GPU ({h})"))
            ),
            format!(
                "Rango: {}",
                match (self.is_hdr(), self.hdr_output()) {
                    (true, true) => "HDR",
                    (true, false) => "HDR, adaptado a pantalla normal",
                    (false, true) if self.settings.auto_hdr => "normal, llevado a HDR",
                    _ => "normal",
                }
            ),
            format!(
                "Fotogramas perdidos: {}",
                m.get("frame-drop-count").unwrap_or("0".into())
            ),
        ]
    }

    pub fn close(&mut self) {
        self.remember();
        self.settings.volume = self.volume;
        self.settings.save();
        self.mpv = None;
    }
}

pub fn display(p: &str) -> String {
    if let Some((_, rest)) = p.split_once("://") {
        rest.trim_end_matches('/').into()
    } else {
        Path::new(p)
            .file_name()
            .map_or(p.into(), |n| n.to_string_lossy().into_owned())
    }
}

fn in_folder(dir: &Path) -> Vec<String> {
    let mut l: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| is_media(p))
        .collect();
    l.sort_by(|a, b| win::natural(a, b));
    l
}
