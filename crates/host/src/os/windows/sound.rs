//! What may play on the speakers a person hears, and whose it is.

use super::keeper::Keeper;
use crate::os::quiet::Voice;
use std::ptr::null;
use windows::Win32::{
    Foundation::{ERROR_NOT_FOUND, PROPERTYKEY},
    Media::Audio::{
        DEVICE_STATE, EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
        IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator, IMMNotificationClient,
        IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator, eMultimedia, eRender,
    },
    System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
};
use windows_core::{HRESULT, Interface, PCWSTR, Ref, Result, implement};

/// The part of the system that knows of sound, as one thread sees it.
pub struct Sound {
    devices: IMMDeviceEnumerator,
    bell: IMMNotificationClient,
    /// The system tells of another device.
    tells: bool,
    speakers: Option<Speakers>,
    keeper: Keeper,
    /// The last field, for it is to go after all the others.
    _thread: Apartment,
}

/// The device that plays now.
struct Speakers {
    manager: IAudioSessionManager2,
    /// Rings when something may play on it.
    bell: Option<IAudioSessionNotification>,
}

impl Sound {
    pub fn open(keeper: &Keeper) -> Result<Self> {
        let thread = Apartment::enter()?;
        let bell: IMMNotificationClient = Bell(keeper.clone()).into();
        // SAFETY: this thread is in an apartment, which it leaves after all this is dropped.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let tells = devices.RegisterEndpointNotificationCallback(&bell).is_ok();
            Ok(Self { devices, bell, tells, speakers: None, keeper: keeper.clone(), _thread: thread })
        }
    }

    /// Whether the system says by itself when something is new.
    pub fn tells(&self) -> bool {
        self.tells && self.speakers.as_ref().is_none_or(|speakers| speakers.bell.is_some())
    }

    /// Another device may play now.
    pub fn moved(&mut self) {
        self.speakers = None;
    }

    /// All that may play. A machine with nothing to hear it has none.
    pub fn voices(&mut self) -> Result<Vec<Playing>> {
        let speakers = match self.speakers.take() {
            Some(speakers) => speakers,
            None => match self.speakers() {
                Err(error) if error.code() == HRESULT::from(ERROR_NOT_FOUND) => return Ok(vec![]),
                speakers => speakers?,
            },
        };
        // One that fails is not kept: the next look opens another.
        let voices = self.playing(&speakers.manager)?;
        self.speakers = Some(speakers.listen(&self.keeper));
        Ok(voices)
    }

    fn speakers(&self) -> Result<Speakers> {
        // SAFETY: these are of this thread, as `self` is.
        let manager = unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?
        };
        Ok(Speakers { manager, bell: None })
    }

    fn playing(&self, manager: &IAudioSessionManager2) -> Result<Vec<Playing>> {
        // SAFETY: these are of this thread, as `self` is.
        let (all, count) = unsafe {
            let all = manager.GetSessionEnumerator()?;
            let count = all.GetCount()?;
            (all, count)
        };
        let mut found = vec![];
        for at in 0..count {
            // SAFETY: the same.
            match unsafe { all.GetSession(at) }.and_then(|session| Playing::of(&session)) {
                Ok(playing) => found.push(playing),
                Err(error) => self.keeper.note(format!("an audio session could not be read: {error}")),
            }
        }
        Ok(found)
    }
}

impl Speakers {
    /// Asks to be told. The system says nothing to who has not looked once.
    fn listen(mut self, keeper: &Keeper) -> Self {
        if self.bell.is_none() {
            let bell: IAudioSessionNotification = Bell(keeper.clone()).into();
            // SAFETY: it is of this thread, and is told to forget the bell before it goes.
            match unsafe { self.manager.RegisterSessionNotification(&bell) } {
                Ok(()) => self.bell = Some(bell),
                Err(error) => keeper.note(format!("what plays is looked at every second: {error}")),
            }
        }
        self
    }
}

impl Drop for Speakers {
    fn drop(&mut self) {
        if let Some(bell) = &self.bell {
            // SAFETY: it was given this bell.
            let _ = unsafe { self.manager.UnregisterSessionNotification(bell) };
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.speakers = None;
        // SAFETY: it was given this bell.
        let _ = unsafe { self.devices.UnregisterEndpointNotificationCallback(&self.bell) };
    }
}

/// A thread that may ask for sound.
struct Apartment;

impl Apartment {
    fn enter() -> Result<Self> {
        // SAFETY: each call that is made here is undone once.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().map(|()| Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: it was entered.
        unsafe { CoUninitialize() };
    }
}

/// What the system calls, on a thread of its own, when something is new.
#[implement(IAudioSessionNotification, IMMNotificationClient)]
struct Bell(Keeper);

impl IAudioSessionNotification_Impl for Bell_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        self.0.stirred();
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Bell_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.0.moved();
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.0.moved();
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        self.0.moved();
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// What one process plays, or may play.
pub struct Playing {
    process: u32,
    volume: ISimpleAudioVolume,
}

impl Playing {
    fn of(session: &IAudioSessionControl) -> Result<Self> {
        // SAFETY: the session is of this thread. One that several processes share says so with a number that is no error.
        let process = unsafe { session.cast::<IAudioSessionControl2>()?.GetProcessId()? };
        Ok(Self { process, volume: session.cast()? })
    }
}

impl Voice for Playing {
    fn process(&self) -> u32 {
        self.process
    }

    fn is_silent(&self) -> Option<bool> {
        // SAFETY: the volume is of this thread.
        unsafe { self.volume.GetMute() }.ok().map(|silent| silent.as_bool())
    }

    fn silence(&self, silent: bool) -> bool {
        // SAFETY: the same, and nobody is told who did it.
        unsafe { self.volume.SetMute(silent, null()) }.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks at what this machine plays and changes nothing of it. One without speakers has an answer too.
    #[test]
    fn what_plays_can_be_listed() {
        let keeper = Keeper::new(|news| panic!("{news:?}")).unwrap();
        let mut sound = Sound::open(&keeper).unwrap();
        for _ in 0..2 {
            assert!(sound.voices().unwrap().iter().all(|playing| playing.is_silent().is_some()));
            sound.moved();
        }
        assert!(sound.tells());
    }
}
