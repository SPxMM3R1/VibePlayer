//! Lista de reproducción: apertura, duraciones y colocación.
use super::*;

impl App {
    pub fn toggle_list(&mut self) {
        self.over.dirty = true;
        if let Some(l) = self.list.take() {
            let h = l.w.h;
            drop(l);
            unsafe {
                let _ = DestroyWindow(h);
            }
            return;
        }
        let Ok(h) = create(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            WS_POPUP,
            CLASS,
            "Lista de reproducción",
            RECT::default(),
            self.over.h,
        ) else {
            return;
        };
        unsafe {
            DragAcceptFiles(h, true);
        }
        self.list = Some(List {
            w: Win {
                scale: self.over.scale,
                ..self.glazed(h, 24.0)
            },
            scroll: 0.0,
            sel: self.player.index,
            at: None,
        });
        self.show_panel();
        self.find_lengths();
    }

    /// Averigua en otro hilo cuánto dura cada video de la lista.
    pub(crate) fn find_lengths(&mut self) {
        if self.list.is_none() {
            return;
        }
        let new: Vec<String> = self
            .player
            .items
            .iter()
            .filter(|f| !f.contains("://") && !self.lengths.contains_key(*f))
            .cloned()
            .collect();
        if new.is_empty() {
            return;
        }
        for f in &new {
            self.lengths.insert(f.clone(), None);
        }
        let target = id(self.main.h);
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            for f in new {
                let Some(t) = win::video_length(&f) else {
                    continue;
                };
                FROM_ENGINE.lock().unwrap().push_back(Ev::Length(f, t));
                unsafe {
                    let _ = PostMessageW(hwnd(target), WM_ENGINE, WPARAM(0), LPARAM(0));
                }
            }
        });
    }

    /// La lista flota sobre los controles, a la derecha, y se oculta con ellos.
    pub(crate) fn place_list(&mut self, w: f32, h: f32) {
        let k = self.over.scale;
        let on = self.panel && unsafe { !IsIconic(self.main.h).as_bool() };
        let high = (LIST_HEAD + 10.0 + self.player.items.len() as f32 * LIST_ROW)
            .clamp(142.0, 412.0)
            .min(h - BELOW - 24.0);
        let Some(l) = &mut self.list else { return };
        let (x, y) = (
            self.placed.left + ((w - EDGE - 350.0) * k).round() as i32,
            self.placed.top + ((h - BELOW - 12.0 - high) * k).round() as i32,
        );
        let at = on.then_some(RECT {
            left: x,
            top: y,
            right: x + (350.0 * k).round() as i32,
            bottom: y + (high * k).round() as i32,
        });
        if l.at == at {
            return;
        }
        l.at = at;
        unsafe {
            let _ = match at {
                Some(a) => SetWindowPos(
                    l.w.h,
                    None,
                    a.left,
                    a.top,
                    a.right - a.left,
                    a.bottom - a.top,
                    SWP_SHOWWINDOW | SWP_NOZORDER | SWP_NOACTIVATE,
                ),
                None => SetWindowPos(
                    l.w.h,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                ),
            };
        }
        l.w.dirty = true;
    }
}
