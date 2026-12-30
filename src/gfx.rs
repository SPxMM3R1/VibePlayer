//! Dibujo con Direct2D sobre DirectComposition: superficies con transparencia real.
use std::{cell::RefCell, collections::HashMap};
use windows::core::{w, Interface, Result, HSTRING};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, HMODULE, HWND};
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    Direct3D::*,
    Direct3D11::*,
    DirectComposition::*,
    DirectWrite::*,
    Dxgi::{Common::*, *},
};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub const fn r(x: f32, y: f32, w: f32, h: f32) -> R {
    R { x, y, w, h }
}
impl R {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn inset(&self, d: f32) -> R {
        r(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    pub fn mid(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Paint {
    Fill,
    Stroke(f32),
}

fn color(c: u32) -> D2D1_COLOR_F {
    let f = |s: u32| ((c >> s) & 255) as f32 / 255.0;
    D2D1_COLOR_F {
        r: f(16),
        g: f(8),
        b: f(0),
        a: f(24),
    }
}
fn p(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

pub struct Gfx {
    d2d: ID2D1Factory1,
    d3d: ID3D11Device,
    dxgi: IDXGIFactory2,
    comp: IDCompositionDevice,
    dc: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle1,
    write: IDWriteFactory5,
    own: Option<IDWriteFontCollection1>,
    font: RefCell<String>,
    formats: RefCell<HashMap<(u32, bool), IDWriteTextFormat>>,
    shapes: RefCell<HashMap<&'static str, ID2D1PathGeometry>>,
    /// Fuente de iconos de Windows: Fluent en Windows 11, MDL2 en Windows 10.
    symbols: HSTRING,
    glyphs: RefCell<HashMap<u32, IDWriteTextFormat>>,
}

pub struct Surface {
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    bitmap: Option<ID2D1Bitmap1>,
    size: (u32, u32),
}

impl Gfx {
    pub fn new(font: &str) -> Result<Gfx> {
        unsafe {
            let mut d3d = None;
            for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                if D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d),
                    None,
                    None,
                )
                .is_ok()
                {
                    break;
                }
            }
            let d3d: ID3D11Device = d3d.ok_or_else(windows::core::Error::from_win32)?;
            let dev: IDXGIDevice = d3d.cast()?;
            let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dc = d2d
                .CreateDevice(&dev)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = dc.CreateSolidColorBrush(&color(0xFFFFFFFF), None)?;
            let round = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    ..Default::default()
                },
                None,
            )?;
            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let own = Self::fonts(&write).ok();
            let mut system = None;
            write.GetSystemFontCollection(false, &mut system, false)?;
            let (mut i, mut found) = (0, BOOL(0));
            if let Some(c) = system {
                let _ = c.FindFamilyName(w!("Segoe Fluent Icons"), &mut i, &mut found);
            }
            let symbols = HSTRING::from(if found.as_bool() {
                "Segoe Fluent Icons"
            } else {
                "Segoe MDL2 Assets"
            });
            Ok(Gfx {
                symbols,
                glyphs: Default::default(),
                d2d,
                dxgi: dev.GetAdapter()?.GetParent()?,
                comp: DCompositionCreateDevice(&dev)?,
                d3d,
                dc,
                brush,
                round,
                write,
                own,
                font: RefCell::new(font.into()),
                formats: Default::default(),
                shapes: Default::default(),
            })
        }
    }

    unsafe fn fonts(write: &IDWriteFactory5) -> Result<IDWriteFontCollection1> {
        let set = write.CreateFontSetBuilder()?;
        for e in std::fs::read_dir(crate::win::base().join("fonts"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if e.path().extension().is_some_and(|x| x == "ttf") {
                set.AddFontFile(
                    &write.CreateFontFileReference(&HSTRING::from(e.path().as_os_str()), None)?,
                )?;
            }
        }
        write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)
    }

    pub fn set_font(&self, name: &str) {
        if *self.font.borrow() != name {
            *self.font.borrow_mut() = name.into();
            self.formats.borrow_mut().clear();
        }
    }
    /// Indica si la fuente incluida está disponible.
    pub fn has_font(&self, name: &str) -> bool {
        let (mut i, mut found) = (0, BOOL(0));
        self.own.as_ref().is_some_and(|c| {
            unsafe { c.FindFamilyName(&HSTRING::from(name), &mut i, &mut found) }.is_ok()
                && found.as_bool()
        })
    }

    /// `above`: el dibujo va sobre el vidrio o las ventanas hijas de esa misma ventana.
    pub fn surface(&self, hwnd: HWND, size: (u32, u32), above: bool) -> Result<Surface> {
        let size = (size.0.max(1), size.1.max(1));
        unsafe {
            let swap = self.dxgi.CreateSwapChainForComposition(
                &self.d3d,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )?;
            let target = self.comp.CreateTargetForHwnd(hwnd, above)?;
            let visual = self.comp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            self.comp.Commit()?;
            Ok(Surface {
                swap,
                _target: target,
                _visual: visual,
                bitmap: None,
                size,
            })
        }
    }

    /// Dibuja en la superficie. `scale` es la escala de la pantalla; todo lo demás va en unidades lógicas.
    pub fn draw(
        &self,
        s: &mut Surface,
        size: (u32, u32),
        scale: f32,
        f: impl FnOnce(&Gfx),
    ) -> Result<()> {
        let size = (size.0.max(1), size.1.max(1));
        unsafe {
            if s.size != size {
                self.dc.SetTarget(None);
                s.bitmap = None;
                s.swap.ResizeBuffers(
                    0,
                    size.0,
                    size.1,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                s.size = size;
            }
            if s.bitmap.is_none() {
                let back: IDXGISurface = s.swap.GetBuffer(0)?;
                s.bitmap = Some(self.dc.CreateBitmapFromDxgiSurface(
                    &back,
                    Some(&D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                        ..Default::default()
                    }),
                )?);
            }
            self.dc.SetTarget(s.bitmap.as_ref().unwrap());
            self.dc.SetDpi(96.0 * scale, 96.0 * scale);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(None);
            f(self);
            let end = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            end?;
            s.swap.Present(0, DXGI_PRESENT(0)).ok()
        }
    }

    fn ink(&self, c: u32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(c)) };
        &self.brush
    }
    pub fn rect(&self, a: R, c: u32) {
        unsafe { self.dc.FillRectangle(&a.d2d(), self.ink(c)) }
    }
    /// Rectángulo con esquinas curvas.
    pub fn pill(&self, a: R, radius: f32, c: u32) {
        unsafe {
            self.dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: a.d2d(),
                    radiusX: radius,
                    radiusY: radius,
                },
                self.ink(c),
            )
        }
    }
    pub fn outline(&self, a: R, radius: f32, width: f32, c: u32) {
        let radius = radius - width / 2.0;
        unsafe {
            self.dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: a.inset(width / 2.0).d2d(),
                    radiusX: radius,
                    radiusY: radius,
                },
                self.ink(c),
                width,
                None,
            )
        }
    }
    /// Icono de la fuente de Windows, centrado en `a`.
    pub fn glyph(&self, ch: char, a: R, size: f32, c: u32) {
        let _ = unsafe { self.symbol(ch, a, size, c) };
    }
    unsafe fn symbol(&self, ch: char, a: R, size: f32, c: u32) -> Result<()> {
        let key = (size * 10.0) as u32;
        let old = self.glyphs.borrow().get(&key).cloned();
        let f = match old {
            Some(f) => f,
            None => {
                let f = self.write.CreateTextFormat(
                    &self.symbols,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("es"),
                )?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                self.glyphs.borrow_mut().insert(key, f.clone());
                f
            }
        };
        let l = self.write.CreateTextLayout(&[ch as u16], &f, a.w, a.h)?;
        self.dc
            .DrawTextLayout(p(a.x, a.y), &l, self.ink(c), D2D1_DRAW_TEXT_OPTIONS_NONE);
        Ok(())
    }
    pub fn circle(&self, x: f32, y: f32, radius: f32, paint: Paint, c: u32) {
        let e = D2D1_ELLIPSE {
            point: p(x, y),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            match paint {
                Paint::Fill => self.dc.FillEllipse(&e, self.ink(c)),
                Paint::Stroke(w) => self.dc.DrawEllipse(&e, self.ink(c), w, None),
            }
        }
    }
    pub fn clip(&self, a: R, f: impl FnOnce()) {
        unsafe {
            self.dc
                .PushAxisAlignedClip(&a.d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
            f();
            self.dc.PopAxisAlignedClip()
        }
    }

    fn format(&self, size: f32, bold: bool) -> Result<IDWriteTextFormat> {
        let key = ((size * 10.0) as u32, bold);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        let name = self.font.borrow();
        let own = self.own.as_ref().filter(|_| self.has_font(&name));
        let family = HSTRING::from(if own.is_some() {
            name.as_str()
        } else {
            "Segoe UI Variable Text"
        });
        let col: Option<IDWriteFontCollection> = own.and_then(|c| c.cast().ok());
        let f = unsafe {
            let f = self.write.CreateTextFormat(
                &family,
                col.as_ref(),
                if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("es"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let dots = self.write.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &dots,
            )?;
            f
        };
        self.formats.borrow_mut().insert(key, f.clone());
        Ok(f)
    }
    fn layout(&self, s: &str, size: f32, bold: bool, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        let t: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let l = self
                .write
                .CreateTextLayout(&t, &self.format(size, bold)?, w.max(0.0), h)?;
            // Cifras del mismo ancho, para que el reloj no baile.
            let ty = self.write.CreateTypography()?;
            ty.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            l.SetTypography(
                &ty,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: t.len() as u32,
                },
            )?;
            Ok(l)
        }
    }
    pub fn text_width(&self, s: &str, size: f32, bold: bool) -> f32 {
        let Ok(l) = self.layout(s, size, bold, 10000.0, 100.0) else {
            return 0.0;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.GetMetrics(&mut m);
        }
        m.width.ceil() + 1.0
    }
    /// Texto en una línea, centrado en vertical y con puntos suspensivos si no cabe.
    pub fn text(&self, s: &str, a: R, size: f32, bold: bool, align: Align, c: u32) {
        let Ok(l) = self.layout(s, size, bold, a.w, a.h) else {
            return;
        };
        unsafe {
            let _ = l.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            self.dc.DrawTextLayout(
                p(a.x, a.y),
                &l,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }

    fn shape(&self, d: &'static str) -> Option<ID2D1PathGeometry> {
        if let Some(g) = self.shapes.borrow().get(d) {
            return Some(g.clone());
        }
        let g = unsafe { self.parse(d) }.ok()?;
        self.shapes.borrow_mut().insert(d, g.clone());
        Some(g)
    }
    /// Trazo con la sintaxis de rutas de SVG (órdenes absolutas M L H V C Q A Z).
    unsafe fn parse(&self, d: &str) -> Result<ID2D1PathGeometry> {
        let g: ID2D1PathGeometry = self.d2d.CreatePathGeometry()?.cast()?;
        let k = g.Open()?;
        let (mut n, mut cmd, mut at, mut open) = (Vec::<f32>::new(), 'M', p(0.0, 0.0), false);
        let mut chars = d.chars().peekable();
        while let Some(&ch) = chars.peek() {
            if ch.is_ascii_alphabetic() {
                cmd = ch;
                chars.next();
                if cmd == 'Z' && open {
                    k.EndFigure(D2D1_FIGURE_END_CLOSED);
                    open = false
                }
                continue;
            }
            if ch == ' ' || ch == ',' {
                chars.next();
                continue;
            }
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() || c == '.' || (c == '-' && s.is_empty()) {
                    s.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            if s.is_empty() {
                chars.next();
                continue;
            }
            n.push(s.parse().unwrap_or(0.0));
            if n.len()
                < match cmd {
                    'H' | 'V' => 1,
                    'M' | 'L' => 2,
                    'Q' => 4,
                    'C' => 6,
                    'A' => 7,
                    _ => 1,
                }
            {
                continue;
            }
            match cmd {
                'M' => {
                    if open {
                        k.EndFigure(D2D1_FIGURE_END_OPEN)
                    }
                    at = p(n[0], n[1]);
                    k.BeginFigure(at, D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                    cmd = 'L'
                }
                'L' => {
                    at = p(n[0], n[1]);
                    k.AddLine(at)
                }
                'H' => {
                    at.x = n[0];
                    k.AddLine(at)
                }
                'V' => {
                    at.y = n[0];
                    k.AddLine(at)
                }
                'Q' => {
                    at = p(n[2], n[3]);
                    k.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: p(n[0], n[1]),
                        point2: at,
                    })
                }
                'C' => {
                    at = p(n[4], n[5]);
                    k.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: p(n[0], n[1]),
                        point2: p(n[2], n[3]),
                        point3: at,
                    })
                }
                'A' => {
                    at = p(n[5], n[6]);
                    k.AddArc(&D2D1_ARC_SEGMENT {
                        point: at,
                        size: D2D_SIZE_F {
                            width: n[0],
                            height: n[1],
                        },
                        rotationAngle: n[2],
                        sweepDirection: if n[4] != 0.0 {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if n[3] != 0.0 {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    })
                }
                _ => {}
            }
            n.clear();
        }
        if open {
            k.EndFigure(D2D1_FIGURE_END_OPEN)
        }
        k.Close()?;
        Ok(g)
    }
    /// Icono dibujado en un cuadro de `grid` unidades, llevado al rectángulo `a`.
    pub fn icon(&self, d: &'static str, a: R, grid: f32, paint: Paint, c: u32) {
        let Some(g) = self.shape(d) else { return };
        let k = a.w / grid;
        unsafe {
            self.dc.SetTransform(&Matrix3x2 {
                M11: k,
                M12: 0.0,
                M21: 0.0,
                M22: k,
                M31: a.x,
                M32: a.y,
            });
            match paint {
                Paint::Fill => self.dc.FillGeometry(&g, self.ink(c), None),
                Paint::Stroke(w) => self.dc.DrawGeometry(&g, self.ink(c), w, &self.round),
            }
            self.dc.SetTransform(&Matrix3x2::identity());
        }
    }
}
