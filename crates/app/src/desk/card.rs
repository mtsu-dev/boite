//! What draws the window on Windows: a graphics card by its Direct3D, else by its OpenGL, else the processor.
//!
//! The picture of Direct3D is one of the compositor, which lets through what is clear in it. A driver may hand on that of
//! an OpenGL without it, as if the window were opaque: what should show the material behind it is black then.

use super::{diary, failure};
use eframe::{
    CreationContext, Error, NativeOptions, Renderer, Result,
    egui_wgpu::WgpuSetup,
    glow::{HasContext as _, RENDERER},
    wgpu::{Adapter, Backend, DeviceDescriptor, DeviceType, Limits, MemoryHints},
};
use serde_json::json;
use std::{cell::Cell, convert::identity, path::Path, sync::Arc};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};

/// Who made the cards that Windows draws itself, in the place of one.
const MICROSOFT: u32 = 0x1414;

/// Opens the window by the first of them that can. After a window that broke Direct3D is not the first: what broke it may
/// be there still, and one whose card goes away breaks at its next frame. Nothing else is tried once there was a window.
pub fn draws(
    folder: &Path,
    is_there: &Cell<bool>,
    opens: impl Fn(Renderer, fn(NativeOptions) -> NativeOptions) -> Result,
) -> Result {
    let missed = |shown: &Result| {
        !is_there.get()
            && matches!(shown, Err(Error::Wgpu(_) | Error::Glutin(_) | Error::NoGlutinConfigs(..) | Error::OpenGL(_)))
    };
    if has_card() && !failure::is_back(folder) {
        let shown = opens(Renderer::Wgpu, |options| tuned(options, true));
        if !missed(&shown) {
            return shown;
        }
    }
    let shown = opens(Renderer::Glow, identity);
    // Windows alone has an OpenGL too old to draw with: the driver of a card brings another, which a virtual machine and
    // many remote sessions lack.
    if missed(&shown) { opens(Renderer::Wgpu, |options| tuned(options, false)) } else { shown }
}

/// Direct3D for a window that mostly rests: little memory held ahead, a picture on its way at a time, and one as large as
/// the card can. The card is the one of the main screen, or the one that a person chose for this program in Windows.
fn tuned(mut options: NativeOptions, needs_card: bool) -> NativeOptions {
    options.wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    if let WgpuSetup::CreateNew(new) = &mut options.wgpu_options.wgpu_setup {
        new.native_adapter_selector = Some(Arc::new(move |all, surface| {
            let draws = |one: &&Adapter| {
                one.get_info().backend == Backend::Dx12
                    && surface.is_none_or(|surface| one.is_surface_supported(surface))
            };
            // Without the need of one, the processor comes first: the card just failed, if there is one.
            let wanted = |one: &&Adapter| draws(one) && (one.get_info().device_type != DeviceType::Cpu) == needs_card;
            let any = || all.iter().find(|one| !needs_card && draws(one));
            all.iter().find(wanted).or_else(any).cloned().ok_or_else(|| "nothing here has Direct3D 12".into())
        }));
        new.device_descriptor = Arc::new(|card| DeviceDescriptor {
            label: Some("window"),
            required_limits: Limits {
                max_texture_dimension_2d: card.limits().max_texture_dimension_2d,
                ..Limits::default()
            },
            memory_hints: MemoryHints::MemoryUsage,
            ..DeviceDescriptor::default()
        });
    }
    options
}

/// Writes down what draws this window.
#[expect(unsafe_code, reason = "an OpenGL is asked only behind its C interface")]
pub fn note(folder: &Path, window: &CreationContext<'_>) {
    let (by, card) = match (&window.wgpu_render_state, &window.gl) {
        (Some(state), _) => ("Direct3D", state.adapter.get_info().name),
        // SAFETY: the OpenGL of this window is the current one while it is made.
        (_, Some(gl)) => ("OpenGL", unsafe { gl.get_parameter_string(RENDERER) }),
        _ => return,
    };
    let message = format!("{by} draws the window, with {card}");
    diary::note(folder, ("window", "shell.window.card"), &message, json!({ "by": by, "card": card }));
}

/// Whether there is a graphics card at all. Asked first, as a window that Direct3D cannot draw takes long to fail.
#[expect(unsafe_code, reason = "the cards are listed only behind a C interface")]
fn has_card() -> bool {
    // SAFETY: each call gives an object that counts who holds it, or an error past the last card.
    unsafe {
        let Ok(all) = CreateDXGIFactory1::<IDXGIFactory1>() else { return false };
        (0..)
            .map_while(|at| all.EnumAdapters1(at).ok())
            .filter_map(|one| one.GetDesc1().ok())
            .any(|card| card.VendorId != MICROSOFT && card.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
    }
}
