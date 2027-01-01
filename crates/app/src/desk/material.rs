//! The material of Windows 11 behind the window: the desktop blurred, a tint of the wallpaper, or nothing. The compositor
//! draws it from one attribute, and it shows wherever the window paints no opaque ground.

#[cfg(not(target_arch = "wasm32"))]
use eframe::Renderer;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use winit::window::Window;

/// What a person has behind the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Material {
    #[default]
    Acrylic,
    Mica,
    Solid,
}

/// `DWMWA_SYSTEMBACKDROP_TYPE`, written down for build 22621 and honoured from this one.
const BACKDROP: (i32, u32) = (38, 22523);
/// What the first builds of Windows 11 draw mica from, on or off. Nobody can read it back.
const MICA: (i32, u32) = (1029, 22000);

/// How many pictures of the window are begun before what is behind it goes, once nobody wants it any more. A picture may
/// wait for the screen behind two others, and until it is there the desktop itself is seen through the last clear one.
const LEAVES: u8 = 4;

/// What a build of Windows draws without a cost that a person feels: before the attribute, acrylic made the window lag
/// each time it was moved. Nothing at all where the only one is a plain ground.
fn offered(build: u32) -> &'static [Material] {
    match build {
        _ if build >= BACKDROP.1 => &[Material::Acrylic, Material::Mica, Material::Solid],
        _ if build >= MICA.1 => &[Material::Mica, Material::Solid],
        _ => &[],
    }
}

impl Material {
    /// The attribute that draws it, and its value there. A plain ground is one of them: any change is one write, whose
    /// last one counts. The accent policies of older Windows are never set, since a backdrop shows no more after one.
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "only Windows is asked for one"))]
    const fn attribute(self, build: u32) -> (i32, u32) {
        if build >= BACKDROP.1 {
            let value = match self {
                Self::Acrylic => 3,
                Self::Mica => 2,
                Self::Solid => 1,
            };
            (BACKDROP.0, value)
        } else {
            (MICA.0, matches!(self, Self::Mica) as u32)
        }
    }
}

/// Puts a material on the window, under dark colours or light ones, or says why the system did not.
type Puts = dyn Fn(Material, bool) -> Result<(), String> + Send + Sync;

/// What the system of this window can put behind it, and what is there now. Nothing for a test, and on any other system.
#[derive(Clone, Default)]
pub struct Glass {
    offers: &'static [Material],
    puts: Option<Arc<Puts>>,
    worn: Option<(Material, bool)>,
    /// How many of those pictures are to come.
    leaves: u8,
}

impl Glass {
    /// That of a window on this build of Windows, which takes a material by this.
    pub fn new(build: u32, puts: impl Fn(Material, bool) -> Result<(), String> + Send + Sync + 'static) -> Self {
        Self { offers: offered(build), puts: Some(Arc::new(puts)), worn: None, leaves: 0 }
    }

    #[cfg(windows)]
    pub fn of(window: &Window, drawn: Renderer) -> Self {
        system::glass(window, drawn).unwrap_or_default()
    }

    #[cfg(not(any(windows, target_arch = "wasm32")))]
    pub fn of(_: &Window, _: Renderer) -> Self {
        Self::default()
    }

    /// The materials there are to choose from.
    pub const fn offers(&self) -> &'static [Material] {
        self.offers
    }

    /// Whether the window went from light to dark, or back, since a material was put there.
    pub fn is_late(&self, dark: bool) -> bool {
        self.worn.is_some_and(|(_, worn)| worn != dark)
    }

    /// Has the window wear it. Says which one it wears, a plain ground in the place of one that this system lacks, once
    /// each time that changed. The grounds are plain from now on, and what was behind them goes when they are seen.
    pub fn wear(&mut self, wanted: Material, dark: bool) -> Option<Result<Material, String>> {
        let puts = self.puts.as_ref().filter(|_| !self.offers.is_empty())?;
        let wanted = if self.offers.contains(&wanted) { wanted } else { Material::Solid };
        let before = self.worn.replace((wanted, dark));
        if before == self.worn {
            return None;
        }
        let was_clear = before.is_some_and(|(worn, _)| worn != Material::Solid);
        if wanted == Material::Solid && (was_clear || self.is_leaving()) {
            self.leaves = LEAVES;
            return None;
        }
        self.leaves = 0;
        let put = puts(wanted, dark);
        if put.is_err() {
            // Asked again with the next choice. Until then the grounds are opaque: nothing is behind them.
            self.worn = Some((Material::Solid, dark));
        }
        (put.is_err() || before.map(|(worn, _)| worn) != Some(wanted)).then_some(put.map(|()| wanted))
    }

    /// The window begins another picture. Says that nothing is behind it any more, once that is so.
    pub fn draws(&mut self) -> Option<Result<Material, String>> {
        self.leaves = self.leaves.checked_sub(1)?;
        let ((worn, dark), puts) = (self.worn?, self.puts.as_ref()?);
        (self.leaves == 0).then(|| puts(worn, dark).map(|()| worn))
    }

    /// Whether something is still behind the window that nobody wants there.
    pub const fn is_leaving(&self) -> bool {
        self.leaves > 0
    }

    /// Whether something shows through the window.
    pub fn is_clear(&self) -> bool {
        self.worn.is_some_and(|(worn, _)| worn != Material::Solid)
    }
}

#[cfg(windows)]
pub use system::opens;

/// Only the compositor of Windows puts something behind a window.
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn opens(options: eframe::NativeOptions) -> eframe::NativeOptions {
    options
}

#[cfg(windows)]
pub(super) mod system {
    use super::{BACKDROP, Glass, Material, offered};
    use eframe::{NativeOptions, Renderer, egui_wgpu::WgpuSetup, wgpu::Dx12SwapchainKind};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Dwm::{
            DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute, DwmSetWindowAttribute,
        },
        Graphics::Gdi::{BLACKNESS, HDC, InvalidateRect, PatBlt},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{DefWindowProcW, WM_ERASEBKGND, WM_NCACTIVATE},
        },
    };
    use windows_registry::LOCAL_MACHINE;
    use winit::{
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::Window,
    };

    /// Among those that look at what the window is told.
    const HEARS: usize = 0xb017e;

    pub fn build() -> u32 {
        let version = LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let build = version.and_then(|version| version.get_string("CurrentBuildNumber"));
        build.ok().and_then(|build| build.parse().ok()).unwrap_or_default()
    }

    /// Has the window made so that what is behind it can show, where the system has something to put there. That is
    /// decided once for its life: over a plain ground nothing of it is seen.
    pub fn opens(mut options: NativeOptions) -> NativeOptions {
        if offered(build()).is_empty() {
            return options;
        }
        match options.renderer {
            // Said to the window alone. Asked of the OpenGL too, it is a sort of pixels that few drivers have, and
            // eframe ends without one: theirs have an alpha anyway, which is all that the compositor reads.
            Renderer::Glow => options.window_builder = Some(Box::new(|window| window.with_transparent(true))),
            // Drawn into the window itself, Direct3D loses its alpha: it is a picture of the compositor instead.
            Renderer::Wgpu => {
                options.viewport.transparent = Some(true);
                if let WgpuSetup::CreateNew(new) = &mut options.wgpu_options.wgpu_setup {
                    new.instance_descriptor.backend_options.dx12.presentation_system =
                        Dx12SwapchainKind::DxgiFromVisual;
                }
            }
        }
        options
    }

    pub fn glass(window: &Window, drawn: Renderer) -> Option<Glass> {
        let RawWindowHandle::Win32(own) = window.window_handle().ok()?.as_raw() else { return None };
        let (own, build) = (own.hwnd.get(), build());
        // The picture that Direct3D draws lies over that of the window.
        let clears = drawn == Renderer::Wgpu;
        Some(Glass::new(build, move |material, dark| put(HWND(own as *mut _), (build, clears), material, dark)))
    }

    /// The compositor may take a value and keep another: what it says that it has is what counts.
    pub fn put(window: HWND, (build, clears): (u32, bool), material: Material, dark: bool) -> Result<(), String> {
        // The backdrop is as light as the window says it is, and follows no theme by itself.
        set(window, DWMWA_USE_IMMERSIVE_DARK_MODE.0, dark.into())?;
        let (name, value) = material.attribute(build);
        set(window, name, value)?;
        if name == BACKDROP.0 {
            let held = get(window, name)?;
            if held != value {
                return Err(format!("the compositor has backdrop {held} and not {value}"));
            }
        }
        let is_clear = material != Material::Solid;
        listen(window, is_clear, clears);
        if is_clear && clears {
            forget(window);
        }
        Ok(())
    }

    #[expect(unsafe_code, reason = "the compositor is asked only behind its C interface")]
    fn set(window: HWND, name: i32, value: u32) -> Result<(), String> {
        let size = size_of::<u32>() as u32;
        // SAFETY: each of these attributes is a number of this size, read before the call returns. A window that is gone
        // is refused.
        let set = unsafe { DwmSetWindowAttribute(window, DWMWINDOWATTRIBUTE(name), (&raw const value).cast(), size) };
        set.map_err(|error| format!("attribute {name} of the window: {error}"))
    }

    #[expect(unsafe_code, reason = "the compositor is asked only behind its C interface")]
    pub fn get(window: HWND, name: i32) -> Result<u32, String> {
        let (mut value, size) = (0_u32, size_of::<u32>() as u32);
        // SAFETY: the attribute is a number of this size, written before the call returns.
        let got = unsafe { DwmGetWindowAttribute(window, DWMWINDOWATTRIBUTE(name), (&raw mut value).cast(), size) };
        got.map(|()| value).map_err(|error| format!("attribute {name} of the window: {error}"))
    }

    /// Puts the function below among those that hear what the window is told, while it has a material.
    #[expect(unsafe_code, reason = "what a window is told passes by its C interface")]
    fn listen(window: HWND, listens: bool, clears: bool) {
        // SAFETY: this is the thread of the window, which outlives nothing of it: the function is of the program itself, and
        // the system forgets it with the window. Added twice it is there once.
        unsafe {
            let _ = if listens {
                SetWindowSubclass(window, Some(hears), HEARS, clears.into())
            } else {
                RemoveWindowSubclass(window, Some(hears), HEARS)
            };
        }
    }

    /// Has the system clear all of the window, but for its pages, before it is drawn next.
    #[expect(unsafe_code, reason = "a window is said to be old only behind its C interface")]
    fn forget(window: HWND) {
        // SAFETY: nothing is read through a pointer: without a rectangle it is all of the window.
        let _ = unsafe { InvalidateRect(Some(window), None, true) };
    }

    /// The compositor takes the backdrop from a window that a person leaves for another, and a flat colour comes in its
    /// place. This one keeps it: its frame is drawn as that of one in use. Who has the keyboard is told by other messages,
    /// which go on.
    ///
    /// Under what Direct3D draws, the system lays white in the window before anything is there, and it would show through
    /// for good. Black is clear to the compositor.
    #[expect(unsafe_code, reason = "what a window is told passes by its C interface")]
    unsafe extern "system" fn hears(
        window: HWND,
        message: u32,
        first: WPARAM,
        second: LPARAM,
        _: usize,
        clears: usize,
    ) -> LRESULT {
        // SAFETY: what the system said is passed on as it came, or as it would say it of a window in use. The last
        // number asks for no drawing of a title bar. What there is to clear comes as the first one, and the pages of the
        // window are cut out of it.
        unsafe {
            match message {
                WM_NCACTIVATE if first.0 == 0 => DefWindowProcW(window, message, WPARAM(1), LPARAM(-1)),
                WM_ERASEBKGND if clears != 0 => {
                    let side = i16::MAX.into();
                    LRESULT(PatBlt(HDC(first.0 as *mut _), 0, 0, side, side, BLACKNESS).0 as isize)
                }
                _ => DefSubclassProc(window, message, first, second),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Material::*, *};
    use std::sync::Mutex;

    #[test]
    fn a_material_is_offered_only_where_windows_draws_it_without_lag() {
        assert!(offered(0).is_empty() && offered(19045).is_empty(), "Windows 10 has a plain ground");
        for (build, all) in [
            (22000, &[Mica, Solid][..]),
            (22522, &[Mica, Solid]),
            (22523, &[Acrylic, Mica, Solid]),
            (26300, &[Acrylic, Mica, Solid]),
        ] {
            assert_eq!(offered(build), all, "{build}");
        }
        // The first builds of Windows 11 have a switch of their own.
        assert_eq!([Mica, Solid].map(|one| one.attribute(22522)), [(1029, 1), (1029, 0)]);
        assert_eq!([Acrylic, Mica, Solid].map(|one| one.attribute(22523)), [(38, 3), (38, 2), (38, 1)]);
    }

    #[test]
    fn a_window_wears_what_its_system_has_and_is_opaque_where_it_was_refused() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let hears = told.clone();
        let mut glass = Glass::new(22000, move |material, dark| {
            hears.lock().unwrap().push((material, dark));
            if dark { Ok(()) } else { Err("no".into()) }
        });
        // Acrylic would lag on this build.
        assert_eq!(glass.wear(Acrylic, true), Some(Ok(Solid)));
        assert!(!glass.is_clear());
        assert_eq!((glass.wear(Mica, true), glass.wear(Mica, true)), (Some(Ok(Mica)), None));
        assert!(glass.is_clear() && glass.is_late(false) && !glass.is_late(true));
        assert_eq!(glass.wear(Mica, false), Some(Err("no".into())));
        assert!(!glass.is_clear() && !glass.is_late(false));
        assert_eq!(*told.lock().unwrap(), [(Solid, true), (Mica, true), (Mica, false)]);

        let mut none = Glass::new(19045, |_, _| panic!("nothing is asked of Windows 10"));
        assert!(none.wear(Acrylic, true).is_none() && !none.is_clear() && none.offers().is_empty());
        assert!(Glass::default().wear(Acrylic, true).is_none());
    }

    #[test]
    fn what_is_behind_the_window_goes_once_it_is_hidden() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let hears = told.clone();
        let mut glass = Glass::new(26300, move |material, _| {
            hears.lock().unwrap().push(material);
            Ok(())
        });
        assert_eq!(glass.wear(Acrylic, true), Some(Ok(Acrylic)));
        assert_eq!((glass.wear(Solid, true), glass.is_clear()), (None, false));
        assert_eq!([(); 5].map(|()| glass.draws()), [None, None, None, Some(Ok(Solid)), None]);
        // Something else is wanted before it went: nothing goes.
        assert_eq!(glass.wear(Mica, true), Some(Ok(Mica)));
        assert_eq!((glass.wear(Solid, true), glass.draws()), (None, None));
        assert_eq!(glass.wear(Acrylic, true), Some(Ok(Acrylic)));
        assert!([(); 5].map(|()| glass.draws()).iter().all(Option::is_none));
        assert_eq!(*told.lock().unwrap(), [Acrylic, Solid, Mica, Acrylic]);
    }

    /// On a real window, that never shows.
    #[cfg(windows)]
    mod held {
        use super::super::{
            BACKDROP,
            Material::{Acrylic, Mica, Solid},
            system::{build, get, put},
        };
        use windows::{
            Win32::{
                Foundation::{COLORREF, HWND, WPARAM},
                Graphics::Gdi::{
                    CreateBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetPixel, SelectObject, SetPixel,
                },
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, SendMessageW, WM_ERASEBKGND, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                    WS_POPUP,
                },
            },
            core::w,
        };

        /// Does this with a window and the build of its Windows, where that has the backdrop.
        #[expect(unsafe_code, reason = "a window of its own is made behind the C interface")]
        fn on_a_window(does: impl FnOnce(HWND, u32)) {
            let build = build();
            assert!(build > 10000, "{build} is no build of Windows");
            if build < BACKDROP.1 {
                eprintln!("skipped: build {build} has no backdrop");
                return;
            }
            let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            // SAFETY: a window of a class of the system, that nothing else knows.
            let made = unsafe {
                CreateWindowExW(style, w!("STATIC"), w!("boite"), WS_POPUP, 0, 0, 200, 200, None, None, None, None)
            };
            let window = made.unwrap();
            does(window, build);
            // SAFETY: the window is of this thread, and gone after this.
            unsafe { DestroyWindow(window) }.unwrap();
        }

        /// Every change between two of them, both ways.
        #[test]
        fn the_compositor_holds_the_one_that_was_asked_last() {
            on_a_window(|window, build| {
                let all = [Acrylic, Mica, Solid];
                for (from, to) in all.into_iter().flat_map(|from| all.map(|to| (from, to))) {
                    for (material, dark) in [(from, true), (to, false)] {
                        put(window, (build, false), material, dark).unwrap();
                        let held = [38, 20].map(|name| get(window, name).unwrap());
                        assert_eq!(held, [material.attribute(build).1, dark.into()], "{from:?} then {to:?}");
                    }
                }
            });
        }

        /// White that was in the window before Direct3D drew over it shows through no more.
        #[test]
        #[expect(unsafe_code, reason = "a pixel is asked for behind the C interface")]
        fn what_lies_under_direct3d_is_cleared() {
            on_a_window(|window, build| {
                put(window, (build, true), Acrylic, true).unwrap();
                // SAFETY: a picture of one pixel, which is of this test alone and given back by it.
                let (before, after) = unsafe {
                    let (ground, pixel) = (CreateCompatibleDC(None), CreateBitmap(1, 1, 1, 32, None));
                    let first = SelectObject(ground, pixel.into());
                    SetPixel(ground, 0, 0, COLORREF(0xff_ff_ff));
                    let before = GetPixel(ground, 0, 0);
                    SendMessageW(window, WM_ERASEBKGND, Some(WPARAM(ground.0 as usize)), None);
                    let after = GetPixel(ground, 0, 0);
                    SelectObject(ground, first);
                    let _ = (DeleteObject(pixel.into()), DeleteDC(ground));
                    (before, after)
                };
                assert_eq!((before, after), (COLORREF(0xff_ff_ff), COLORREF(0)));
            });
        }
    }
}
