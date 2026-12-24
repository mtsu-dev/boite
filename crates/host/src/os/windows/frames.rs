//! What a window shows, by `Windows.Graphics.Capture`: the system reads the surface that the window drew on. So one that
//! is under another is whole, one that draws with the graphics card is not black, and nobody waits for one that hangs.

use crate::windows::Picture;
use std::{
    ffi::c_void,
    slice,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{E_FAIL, HMODULE, HWND},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
                ID3D11DeviceContext, ID3D11Texture2D,
            },
            Dxgi::IDXGIDevice,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
        },
    },
    core::{Error, IInspectable, Interface as _, Ref, Result, factory},
};

/// How long the first one takes at the most. After it one comes only when the window changes.
const FIRST: Duration = Duration::from_millis(1500);
/// One that is read, and one that the system draws meanwhile.
const BUFFERS: i32 = 2;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// The newest one that nobody read.
#[derive(Default)]
struct Newest {
    frame: Mutex<Option<Direct3D11CaptureFrame>>,
    came: Condvar,
}

impl Newest {
    fn lock(&self) -> MutexGuard<'_, Option<Direct3D11CaptureFrame>> {
        self.frame.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A window whose surface is followed.
pub struct Frames {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    newest: Arc<Newest>,
    last: Option<Picture>,
}

impl Frames {
    pub fn open(window: *mut c_void) -> Result<Self> {
        let (device, context) = device()?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: it takes any number, and refuses that of no window.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(HWND(window)) }?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&shared(&device)?, FORMAT, BUFFERS, size)?;
        let newest = Arc::<Newest>::default();
        let held = newest.clone();
        // Each is taken as it comes, for the system drops those it has no room for, and they are the newer ones.
        pool.FrameArrived(&TypedEventHandler::new(
            move |pool: Ref<Direct3D11CaptureFramePool>, _: Ref<IInspectable>| {
                let old = held.lock().replace(pool.ok()?.TryGetNextFrame()?);
                held.came.notify_all();
                old.map_or(Ok(()), |old| old.Close())
            },
        ))?;
        let session = pool.CreateCaptureSession(&item)?;
        // An older Windows knows neither: it draws a border around the window, and the mouse.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture()?;
        Ok(Self { device, context, pool, session, size, newest, last: None })
    }

    /// What the window shows now. That is what it showed before when it did not change.
    pub fn picture(&mut self) -> Result<Picture> {
        let mut newest = self.newest.lock();
        if newest.is_none() && self.last.is_none() {
            let is_none = |frame: &mut Option<_>| frame.is_none();
            let waited = self.newest.came.wait_timeout_while(newest, FIRST, is_none);
            newest = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        let frame = newest.take();
        drop(newest);
        if let Some(frame) = frame {
            self.last = Some(self.read(&frame)?);
            let size = frame.ContentSize()?;
            frame.Close()?;
            if size != self.size && size.Width > 0 && size.Height > 0 {
                self.pool.Recreate(&shared(&self.device)?, FORMAT, BUFFERS, size)?;
                self.size = size;
            }
        }
        self.last.clone().ok_or_else(|| Error::new(E_FAIL, "the system gave no picture of it in time"))
    }

    /// The buffer has the size the window had at first, and what is outside of a smaller one is old.
    fn read(&self, frame: &Direct3D11CaptureFrame) -> Result<Picture> {
        let (seen, surface) = (frame.ContentSize()?, frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?);
        let (mut about, mut copy, mut read) =
            (D3D11_TEXTURE2D_DESC::default(), None, D3D11_MAPPED_SUBRESOURCE::default());
        // SAFETY: all of these are ours, on one device, and only this thread uses its context now.
        let copy = unsafe {
            let texture: ID3D11Texture2D = surface.GetInterface()?;
            texture.GetDesc(&raw mut about);
            let readable = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
                MiscFlags: 0,
                ..about
            };
            self.device.CreateTexture2D(&raw const readable, None, Some(&raw mut copy))?;
            let copy = copy.ok_or_else(Error::empty)?;
            self.context.CopyResource(&copy, &texture);
            copy
        };
        let side = |seen: i32, whole: u32| u32::try_from(seen).unwrap_or(0).min(whole);
        let (width, height) = (side(seen.Width, about.Width), side(seen.Height, about.Height));
        if width == 0 || height == 0 {
            return Err(Error::new(E_FAIL, "it has no size"));
        }
        // SAFETY: a row is at least as long as the pixels in it, the last one ends with them, and nobody writes to them
        // until they are given back.
        let pixels = unsafe {
            self.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&raw mut read))?;
            let (across, row) = (width as usize * 4, read.RowPitch as usize);
            let all = slice::from_raw_parts(read.pData.cast::<u8>(), row * (height as usize - 1) + across);
            let pixels = all.chunks(row).flat_map(|row| row[..across].as_chunks::<4>().0);
            let pixels = pixels.flat_map(|&[blue, green, red, _]| [red, green, blue]).collect();
            self.context.Unmap(&copy, 0);
            pixels
        };
        Ok(Picture { width, height, pixels })
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        // Whatever still refers to them, the window is followed no more.
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// The graphics card, or what stands in for one.
fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut why = Error::empty();
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let (mut device, mut context) = (None, None);
        // SAFETY: it writes to these two, which are empty.
        let made = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        };
        match (made, device, context) {
            (Ok(()), Some(device), Some(context)) => return Ok((device, context)),
            (made, ..) => why = made.err().unwrap_or(why),
        }
    }
    Err(why)
}

/// The same device, as the capture knows it.
fn shared(device: &ID3D11Device) -> Result<IDirect3DDevice> {
    let device: IDXGIDevice = device.cast()?;
    // SAFETY: the device is there for as long as what is made of it.
    unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device) }?.cast()
}
