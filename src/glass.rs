//! Vidrio con esquinas curvas: desenfoca lo que hay detrás de la ventana.
//!
//! El acrílico de DWM siempre es rectangular, así que aquí se usa Windows.UI.Composition, que sí
//! permite recortarlo con una forma y con el borde suavizado.
use windows::core::{Interface, Result};
use windows::Foundation::Numerics::Vector2;
use windows::System::DispatcherQueueController;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::*,
    System::WinRT::{Composition::ICompositorDesktopInterop, *},
};
use windows::UI::Composition::{
    CompositionRoundedRectangleGeometry, Compositor, Desktop::DesktopWindowTarget, SpriteVisual,
};

pub struct Glass {
    compositor: Compositor,
    _queue: DispatcherQueueController,
}
pub struct Pane {
    _target: DesktopWindowTarget,
    visual: SpriteVisual,
    shape: CompositionRoundedRectangleGeometry,
}

impl Glass {
    pub fn new() -> Result<Glass> {
        unsafe {
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })?;
            Ok(Glass {
                compositor: Compositor::new()?,
                _queue: queue,
            })
        }
    }
    pub fn pane(&self, h: HWND) -> Result<Pane> {
        unsafe {
            let on = 1i32;
            DwmSetWindowAttribute(h, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4)?;
            let target = self
                .compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(h, false)?;
            let visual = self.compositor.CreateSpriteVisual()?;
            visual.SetBrush(&self.compositor.CreateHostBackdropBrush()?)?;
            let shape = self.compositor.CreateRoundedRectangleGeometry()?;
            visual.SetClip(&self.compositor.CreateGeometricClipWithGeometry(&shape)?)?;
            target.SetRoot(&visual)?;
            Ok(Pane {
                _target: target,
                visual,
                shape,
            })
        }
    }
}
impl Pane {
    /// Tamaño y radio en píxeles reales.
    pub fn shape(&self, w: f32, h: f32, radius: f32) {
        let _ = self.visual.SetSize(Vector2 { X: w, Y: h });
        let _ = self.shape.SetSize(Vector2 { X: w, Y: h });
        let _ = self.shape.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        });
    }
}
