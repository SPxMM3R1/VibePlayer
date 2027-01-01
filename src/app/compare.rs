//! Comparación dividida: a la izquierda el original y a la derecha el resultado mejorado.
//!
//! El motor principal no cambia mientras se compara. Un segundo libmpv, sin filtros ni
//! mejoras, abre el mismo vídeo y pinta solo la mitad izquierda del rectángulo de imagen.
use super::*;
use std::time::{Duration, Instant};

type StdResult<T, E = String> = std::result::Result<T, E>;

const RAW_TIMEOUT: Duration = Duration::from_secs(7);
const SYNC_SETTLE: Duration = Duration::from_millis(450);
const DRIFT_LIMIT: f64 = 0.20;
const READY_SEEK: f64 = 0.035;

/// Geometría de la comparación, en píxeles del cliente y en unidades lógicas de la ventana.
pub(crate) struct SplitPlan {
    pub(crate) video: R,
    pub(crate) divider: f32,
    raw: RECT,
    crop: String,
    aspect: String,
}

pub(crate) struct Compare {
    mpv: Mpv,
    hwnd: HWND,
    pub(crate) ready: bool,
    pub(crate) plan: SplitPlan,
    started: Instant,
    last_seek: Instant,
    restore_subs: bool,
}

fn main_time(player: &Player) -> f64 {
    player
        .mpv
        .as_ref()
        .and_then(|m| m.get("time-pos"))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(player.time)
}

/// Calcula el rectángulo de imagen y la mitad izquierda que pintará el motor original.
fn plan_from(
    src_w: i32,
    src_h: i32,
    display_aspect: f64,
    client: (i32, i32),
    scale: f32,
) -> StdResult<SplitPlan, &'static str> {
    let (cw, ch) = client;
    if src_w < 2
        || src_h < 2
        || cw < 2
        || ch < 2
        || !display_aspect.is_finite()
        || display_aspect <= 0.0
    {
        return Err("El vídeo aún no está listo para comparar.");
    }
    let mut vw = cw;
    let mut vh = ch;
    let window_aspect = cw as f64 / ch as f64;
    if window_aspect > display_aspect {
        vw = ((ch as f64 * display_aspect).round() as i32).clamp(1, cw);
    } else if window_aspect < display_aspect {
        vh = ((cw as f64 / display_aspect).round() as i32).clamp(1, ch);
    }
    let vx = (cw - vw) / 2;
    let vy = (ch - vh) / 2;
    let raw_w = (vw / 2).max(1);
    let raw = RECT {
        left: vx,
        top: vy,
        right: vx + raw_w,
        bottom: vy + vh,
    };
    let k = if scale > 0.0 { scale } else { 1.0 };
    let video = r(vx as f32 / k, vy as f32 / k, vw as f32 / k, vh as f32 / k);
    let divider = (vx + raw_w) as f32 / k;
    let crop = format!("{}x{}+0+0", (src_w / 2).max(1), src_h);
    // mpv aplica el aspecto al fotograma completo antes de recortar: al recortar la mitad
    // izquierda, el resultado mide la mitad de ancho. Por eso el motor original recibe el
    // aspecto del vídeo entero (no el de su ventana), y así llena justo el rectángulo raw.
    let aspect = format!("{:.8}", vw as f64 / vh as f64);
    Ok(SplitPlan {
        video,
        divider,
        raw,
        crop,
        aspect,
    })
}

fn split_plan(main: &Mpv, client: (i32, i32), scale: f32) -> StdResult<SplitPlan> {
    let rot = main.number("video-params/rotate").round() as i64;
    let opt_rot = main.number("video-rotate").round() as i64;
    if rot.rem_euclid(360) != 0 || opt_rot.rem_euclid(360) != 0 {
        return Err("La comparación no está disponible con el vídeo girado.".into());
    }
    let src_w = main.number("video-params/w").round() as i32;
    let src_h = main.number("video-params/h").round() as i32;
    if src_w < 2 || src_h < 2 {
        return Err("El vídeo aún no está listo para comparar.".into());
    }
    let crop_w = main.number("video-params/crop-w").round() as i32;
    let crop_h = main.number("video-params/crop-h").round() as i32;
    if crop_w > 0 && crop_h > 0 && ((crop_w - src_w).abs() > 1 || (crop_h - src_h).abs() > 1) {
        return Err("La comparación no está disponible para vídeos recortados.".into());
    }
    let dw = main.number("dwidth");
    let dh = main.number("dheight");
    let aspect = if dw > 0.0 && dh > 0.0 {
        dw / dh
    } else {
        let a = main.number("video-params/aspect");
        if a > 0.0 {
            a
        } else {
            src_w as f64 / src_h as f64
        }
    };
    plan_from(src_w, src_h, aspect, client, scale).map_err(str::to_owned)
}

/// Inicia un libmpv auxiliar que pinta el vídeo sin mejoras en la ventana hija indicada.
fn start_raw(hwnd: HWND, main: &Mpv, plan: &SplitPlan, path: &str, start: f64) -> StdResult<Mpv> {
    let mut m = Mpv::load(&win::base().join("libmpv-2.dll"))?;
    let wid = (hwnd.0 as isize).to_string();
    let gpu = main
        .get("gpu-api")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "d3d11".into());
    let hwdec = main
        .get("hwdec")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "auto-safe".into());
    let deinterlace = main
        .get("deinterlace")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "auto".into());
    let opts: &[(&str, &str)] = &[
        ("wid", wid.as_str()),
        ("config", "no"),
        ("terminal", "no"),
        ("msg-level", "all=no"),
        ("idle", "yes"),
        ("force-window", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-cursor", "no"),
        ("vo", "gpu-next"),
        ("gpu-api", gpu.as_str()),
        ("hwdec", hwdec.as_str()),
        ("deinterlace", deinterlace.as_str()),
        ("keep-open", "yes"),
        ("deband", "no"),
        ("scale", "lanczos"),
        ("scale-antiring", "0.0"),
        ("audio-channels", "auto-safe"),
        ("ao", "null"),
        ("mute", "yes"),
        ("volume", "0"),
        ("pause", "no"),
        ("video-sync", "audio"),
        ("interpolation", "no"),
        ("sub-auto", "no"),
        ("sid", "no"),
        ("secondary-sid", "no"),
        ("sub-visibility", "no"),
        ("hr-seek", "yes"),
        ("ytdl", "no"),
        ("video-crop", plan.crop.as_str()),
        ("video-aspect-override", plan.aspect.as_str()),
        ("tone-mapping", "auto"),
        ("inverse-tone-mapping", "no"),
        ("target-peak", "auto"),
    ];
    for (k, v) in opts {
        m.option(k, v);
    }
    m.start(&[], |_| {})
        .map_err(|_| "No se pudo iniciar la comparación.".to_string())?;
    let start = format!("start={start:.3}");
    if m.command(&["loadfile", path, "replace", "-1", &start]) < 0 {
        return Err("No se pudo abrir el vídeo para comparar.".into());
    }
    Ok(m)
}

impl App {
    /// Activa o desactiva el interruptor de comparación dividida.
    pub(crate) fn cal_compare(&mut self, on: bool) {
        if on {
            if self.calidad.is_none() || self.player.exp_compare {
                return;
            }
            if let Err(msg) = self.start_split_compare() {
                self.compare_error(&msg);
                return;
            }
            self.player.exp_compare = true;
            self.hide_panel();
            if let Some(q) = &self.calidad {
                unsafe {
                    let _ = ShowWindow(q.w.h, SW_HIDE);
                }
            }
            self.after(T_COMPARE, 60);
            self.over.dirty = true;
            self.redraw();
        } else if self.player.exp_compare || self.compare.is_some() {
            self.stop_split_compare();
        }
    }

    fn start_split_compare(&mut self) -> StdResult<()> {
        if self.compare.is_some() {
            return Ok(());
        }
        if !self.player.loaded || self.player.current().is_none() {
            return Err("No hay ningún vídeo que comparar.".into());
        }
        let plan = {
            let main = self
                .player
                .mpv
                .as_ref()
                .ok_or_else(|| "No hay ningún vídeo que comparar.".to_string())?;
            split_plan(main, win::client(self.main.h), self.main.scale)?
        };
        let path = self.player.current().unwrap_or_default().to_owned();
        let start = main_time(&self.player);
        let raw = create(
            WINDOW_EX_STYLE(0),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            w!("STATIC"),
            "",
            RECT {
                left: plan.raw.left,
                top: plan.raw.top,
                right: plan.raw.right,
                bottom: plan.raw.bottom,
            },
            self.main.h,
        )
        .map_err(|_| "No se pudo crear la vista dividida.".to_string())?;
        let mpv = match self
            .player
            .mpv
            .as_ref()
            .map(|main| start_raw(raw, main, &plan, &path, start))
        {
            Some(Ok(m)) => m,
            Some(Err(e)) => {
                unsafe {
                    let _ = DestroyWindow(raw);
                }
                return Err(e);
            }
            None => {
                unsafe {
                    let _ = DestroyWindow(raw);
                }
                return Err("No hay ningún vídeo que comparar.".into());
            }
        };
        let restore_subs = self.player.subs;
        if restore_subs {
            if let Some(main) = &self.player.mpv {
                main.flag("sub-visibility", false);
            }
        }
        self.compare = Some(Compare {
            mpv,
            hwnd: raw,
            ready: false,
            plan,
            started: Instant::now(),
            last_seek: Instant::now(),
            restore_subs,
        });
        Ok(())
    }

    pub(crate) fn stop_split_compare(&mut self) {
        self.finish_split_compare(true);
    }

    /// Cierra la comparación sin volver a mostrar el diálogo (por ejemplo, al cerrarlo o salir).
    pub(crate) fn discard_split_compare(&mut self) {
        self.finish_split_compare(false);
    }

    fn finish_split_compare(&mut self, show_dialog: bool) {
        self.stop(T_COMPARE);
        self.player.exp_compare = false;
        if let Some(c) = self.compare.take() {
            if c.restore_subs {
                if let Some(main) = &self.player.mpv {
                    main.flag("sub-visibility", true);
                }
            }
            unsafe {
                let _ = ShowWindow(c.hwnd, SW_HIDE);
            }
            let Compare { mpv, hwnd, .. } = c;
            drop(mpv);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Some(q) = &mut self.calidad {
            q.w.pressed = None;
            q.w.hover = None;
            q.w.dirty = true;
        }
        self.over.pressed = None;
        self.over.hover = None;
        self.over.dirty = true;
        if show_dialog {
            self.redraw();
            if let Some(q) = &self.calidad {
                unsafe {
                    let _ = ShowWindow(
                        q.w.h,
                        if self.opts.activate {
                            SW_SHOW
                        } else {
                            SW_SHOWNOACTIVATE
                        },
                    );
                    let _ = SetWindowPos(
                        q.w.h,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    if self.opts.activate {
                        let _ = SetForegroundWindow(q.w.h);
                    }
                }
            }
        }
        self.over.dirty = true;
    }

    fn compare_error(&mut self, msg: &str) {
        self.osd = Some(Notice::Text(msg.to_string()));
        self.after(T_OSD, 2600);
        self.over.dirty = true;
        self.redraw();
    }

    fn fail_split_compare(&mut self, msg: &str) {
        if self.player.exp_compare || self.compare.is_some() {
            self.stop_split_compare();
        }
        self.compare_error(msg);
    }

    /// Vigila la carga del motor auxiliar y mantiene la sincronía con el principal.
    pub(crate) fn compare_tick(&mut self) {
        if !self.player.exp_compare || self.compare.is_none() {
            self.stop(T_COMPARE);
            return;
        }
        if !self.player.loaded || self.player.current().is_none() {
            self.fail_split_compare("La reproducción se detuvo.");
            return;
        }
        let (now, paused, ended) = (
            main_time(&self.player),
            self.player.paused,
            self.player.ended,
        );
        let mut make_ready = false;
        let mut abort = false;
        if let Some(c) = self.compare.as_mut() {
            if !c.ready {
                if c.started.elapsed() > RAW_TIMEOUT {
                    abort = true;
                } else {
                    let loaded = c
                        .mpv
                        .get("time-pos")
                        .and_then(|v| v.parse::<f64>().ok())
                        .is_some()
                        && c.mpv.number("video-params/w") > 0.0;
                    if loaded {
                        let raw_time = c.mpv.number("time-pos");
                        if paused || (raw_time - now).abs() > READY_SEEK {
                            c.mpv.set("time-pos", &format!("{now:.3}"));
                        }
                        c.mpv.flag("pause", paused);
                        c.last_seek = Instant::now();
                        c.ready = true;
                        make_ready = true;
                    }
                }
            }
        }
        if abort {
            self.fail_split_compare("No se pudo preparar la comparación.");
            return;
        }
        if make_ready {
            if let Some(c) = &self.compare {
                unsafe {
                    let _ = SetWindowPos(
                        c.hwnd,
                        HWND_TOP,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                }
            }
            self.over.dirty = true;
            self.redraw();
        }
        if self.compare.as_ref().is_some_and(|c| c.ready) {
            self.sync_split_compare(now, paused, ended);
        }
        let wait = if self.compare.as_ref().is_some_and(|c| c.ready) {
            120
        } else {
            60
        };
        self.after(T_COMPARE, wait);
    }

    fn sync_split_compare(&mut self, now: f64, paused: bool, ended: bool) {
        let Some(c) = self.compare.as_mut() else {
            return;
        };
        if !c.ready {
            return;
        }
        if ended {
            if c.mpv.get("pause").as_deref() != Some("yes") {
                c.mpv.flag("pause", true);
            }
            return;
        }
        let raw_paused = c.mpv.get("pause").as_deref() == Some("yes");
        if raw_paused != paused {
            c.mpv.flag("pause", paused);
        }
        if paused || c.last_seek.elapsed() < SYNC_SETTLE {
            return;
        }
        let raw = c.mpv.number("time-pos");
        if (raw - now).abs() > DRIFT_LIMIT && (raw > 0.0 || now > 0.0) {
            c.mpv.set("time-pos", &format!("{now:.3}"));
            c.last_seek = Instant::now();
        }
    }

    /// El motor auxiliar está listo y visible.
    pub fn compare_ready(&self) -> bool {
        self.compare.as_ref().is_some_and(|c| c.ready)
    }

    /// Ventana del motor original, para pruebas.
    pub fn compare_hwnd(&self) -> Option<HWND> {
        self.compare.as_ref().map(|c| c.hwnd)
    }

    /// Posición actual del motor original, para pruebas.
    pub fn compare_time(&self) -> f64 {
        self.compare
            .as_ref()
            .map_or(0.0, |c| c.mpv.number("time-pos"))
    }

    /// Propiedad del motor original, para pruebas.
    pub fn compare_property(&self, name: &str) -> Option<String> {
        self.compare.as_ref().and_then(|c| c.mpv.get(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_divides_video_in_halves() {
        let p = plan_from(1280, 720, 16.0 / 9.0, (1100, 619), 1.0).unwrap();
        assert_eq!(p.video, r(0.0, 0.0, 1100.0, 619.0));
        assert_eq!(
            (p.raw.left, p.raw.top, p.raw.right, p.raw.bottom),
            (0, 0, 550, 619)
        );
        assert_eq!(p.divider, 550.0);
        assert_eq!(p.crop, "640x720+0+0");
        assert!((p.aspect.parse::<f64>().unwrap() - 1100.0 / 619.0).abs() < 1e-6);
    }

    #[test]
    fn plan_respects_letterboxing_and_scale() {
        let p = plan_from(640, 480, 4.0 / 3.0, (1100, 619), 1.0).unwrap();
        assert_eq!(p.video, r(137.0, 0.0, 825.0, 619.0));
        assert_eq!(
            (p.raw.left, p.raw.top, p.raw.right, p.raw.bottom),
            (137, 0, 549, 619)
        );
        assert_eq!(p.divider, 549.0);
        assert_eq!(p.crop, "320x480+0+0");
        assert!((p.aspect.parse::<f64>().unwrap() - 825.0 / 619.0).abs() < 1e-6);

        let p = plan_from(1280, 720, 16.0 / 9.0, (1375, 774), 1.25).unwrap();
        assert_eq!(p.video, r(0.0, 0.0, 1100.0, 618.4));
        assert!((p.divider - 549.6).abs() < 1e-4);
    }

    #[test]
    fn plan_gives_raw_the_aspect_of_the_whole_video() {
        // Captura de referencia: ventana 1697x969 con vídeo a 1.75. El motor original recibe
        // el aspecto completo y, tras recortar su mitad izquierda, llena los 848 px de su ventana.
        let p = plan_from(1920, 1080, 1.75, (1696, 968), 1.0).unwrap();
        let aspect: f64 = p.aspect.parse().unwrap();
        let raw_aspect = (p.raw.right - p.raw.left) as f64 / (p.raw.bottom - p.raw.top) as f64;
        assert!((aspect - 1.75).abs() < 1e-6);
        assert!((aspect / 2.0 - raw_aspect).abs() < 1e-6);
    }

    #[test]
    fn invalid_plan_is_rejected() {
        assert!(plan_from(0, 720, 16.0 / 9.0, (1100, 619), 1.0).is_err());
        assert!(plan_from(1280, 720, 0.0, (1100, 619), 1.0).is_err());
        assert!(plan_from(1280, 720, 16.0 / 9.0, (0, 0), 1.0).is_err());
    }
}
