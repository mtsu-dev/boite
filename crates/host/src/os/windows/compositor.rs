//! What the system has of a window (Windows Graphics Capture), for one that does not draw itself when it is asked to: it
//! hangs, or only the graphics card has its picture.

use super::view::cut;
use crate::windows::Picture;
use anyhow::{Context, Result, ensure};
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use std::{
    ffi::c_void,
    mem::forget,
    ptr::{null, null_mut},
    slice,
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    Graphics::{
        Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext,
                ID3D11Texture2D,
            },
            Dxgi::IDXGIDevice,
        },
        System::WinRT::{Direct3D11::IDirect3DDxgiInterfaceAccess, Graphics::Capture::IGraphicsCaptureItemInterop},
    },
};
use windows_core::{HRESULT, IInspectable, Interface, factory};

/// How long the first picture may take.
const FIRST: Duration = Duration::from_millis(1500);

pub fn picture(id: *mut c_void) -> Result<Picture> {
    let card = Card::open()?;
    let windows = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    // SAFETY: a number of no window is refused.
    let item: GraphicsCaptureItem = unsafe { windows.CreateForWindow(HWND(id))? };
    let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
    let pictures = Direct3D11CaptureFramePool::CreateFreeThreaded(&card.shared, format, 1, item.Size()?)?;
    let session = pictures.CreateCaptureSession(&item)?;
    // Neither the pointer nor a border around the window. An older Windows cannot leave them out.
    let _ = (session.SetIsCursorCaptureEnabled(false), session.SetIsBorderRequired(false));
    session.StartCapture()?;
    let start = Instant::now();
    let first = loop {
        match pictures.TryGetNextFrame() {
            Ok(first) => break Some(first),
            Err(_) if start.elapsed() < FIRST => sleep(Duration::from_millis(4)),
            Err(_) => break None,
        }
    };
    let picture = first.context("the system has no picture of it").and_then(|first| card.read(&first));
    let _ = (session.Close(), pictures.Close());
    picture
}

/// The graphics card, or the processor where there is none, as both sides know it.
struct Card {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    shared: IDirect3DDevice,
}

impl Card {
    fn open() -> Result<Self> {
        type Nothing = *const c_void;
        type Create = unsafe extern "system" fn(
            Nothing,
            D3D_DRIVER_TYPE,
            Nothing,
            u32,
            Nothing,
            u32,
            u32,
            *mut Option<ID3D11Device>,
            *mut c_void,
            *mut Option<ID3D11DeviceContext>,
        ) -> HRESULT;
        type Share = unsafe extern "system" fn(*mut c_void, *mut Option<IInspectable>) -> HRESULT;

        let (mut device, mut context, mut shared) = (None, None, None);
        // SAFETY: the library is the system's own and stays, for it leaves threads behind. The functions have these
        // shapes, and what they write to is there.
        unsafe {
            // A Windows without a screen may not have it.
            let library = Library::load_with_flags("d3d11.dll", LOAD_LIBRARY_SEARCH_SYSTEM32)?;
            let create = *library.get::<Create>(b"D3D11CreateDevice\0")?;
            let share = *library.get::<Share>(b"CreateDirect3D11DeviceFromDXGIDevice\0")?;
            forget(library);
            let mut open = |driver| {
                let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT.0;
                let version = D3D11_SDK_VERSION;
                create(null(), driver, null(), flags, null(), 0, version, &raw mut device, null_mut(), &raw mut context)
            };
            open(D3D_DRIVER_TYPE_HARDWARE).ok().or_else(|_| open(D3D_DRIVER_TYPE_WARP).ok())?;
            let device: ID3D11Device = device.context("there is no graphics card")?;
            share(device.cast::<IDXGIDevice>()?.as_raw(), &raw mut shared).ok()?;
            let shared = shared.context("the graphics card is not shared")?.cast()?;
            Ok(Self { device, context: context.context("the graphics card takes no orders")?, shared })
        }
    }

    fn read(&self, seen: &Direct3D11CaptureFrame) -> Result<Picture> {
        let size = seen.ContentSize()?;
        let seen = seen.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?;
        let (mut about, mut copy) = (D3D11_TEXTURE2D_DESC::default(), None);
        let mut lines = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the copy is as large as what is copied, and its lines are there until they are given back.
        unsafe {
            let seen: ID3D11Texture2D = seen.GetInterface()?;
            seen.GetDesc(&raw mut about);
            // One that the processor may read.
            (about.Usage, about.BindFlags, about.MiscFlags) = (D3D11_USAGE_STAGING, 0, 0);
            about.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
            self.device.CreateTexture2D(&raw const about, None, Some(&raw mut copy))?;
            let copy = copy.context("there is no memory for a picture")?;
            self.context.CopyResource(&copy, &seen);
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&raw mut lines))?;
            let side = |shown: i32, whole: u32| u32::try_from(shown).unwrap_or(0).min(whole);
            let (width, height) = (side(size.Width, about.Width), side(size.Height, about.Height));
            let line = lines.RowPitch as usize;
            let all = slice::from_raw_parts(lines.pData.cast::<u8>(), line * height as usize);
            let pixels = cut(all, line, (0, 0), (width, height));
            self.context.Unmap(&copy, 0);
            ensure!(!pixels.is_empty(), "the picture of it is empty");
            Ok(Picture { width, height, pixels })
        }
    }
}
