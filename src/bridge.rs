//! The memory shared by the app and the module that Windows loads inside the real devices.
//!
//! The module writes what the device hears or plays here, and puts back what the app answers.
//! Everyone runs at the pace of the device, so nothing drifts. This file belongs to both.
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::{Acquire, Relaxed, Release}};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileSizeEx, OPEN_EXISTING};
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile};
use windows::core::{GUID, HSTRING};

/// Changes with the layout: an app and a module that disagree ignore each other.
pub const VERSION: u32 = 0x5645_4C02;
/// Frames, a power of two: 170 ms at 192 kHz.
const ROOM: usize = 32768;

/// Everything is atomic and any value is acceptable: a wrong one gives a wrong sound, never a crash.
#[repr(C)]
pub struct Bridge {
    pub version: AtomicU32,
    /// Goes up with each block the app answers. Still means closed: the microphone passes untouched.
    pub app_beat: AtomicU32,
    /// The device chosen in the app, as the four parts of its GUID.
    target: [AtomicU32; 4],
    /// Several modules may run on one device. A single one writes it here.
    pub owner: AtomicU32,
    pub module_beat: AtomicU32,
    pub rate: AtomicU32,
    /// How far the modules got, for the journal of the installer: created, on a known device,
    /// formats refused, set up, channels, turns, last device.
    pub steps: [AtomicU32; 7],
    pub heard: Ring,
    pub answer: Ring,
}

#[repr(C)]
pub struct Ring {
    /// Frames written since the beginning, wrapping around.
    pos: AtomicU32,
    data: [[AtomicU32; 2]; ROOM],
}

impl Ring {
    pub fn write(&self, frames: impl Iterator<Item = [f32; 2]>) {
        let mut pos = self.pos.load(Relaxed);
        for frame in frames {
            let slot = &self.data[pos as usize % ROOM];
            slot.iter().zip(frame).for_each(|(s, x)| s.store(x.to_bits(), Relaxed));
            pos = pos.wrapping_add(1);
        }
        self.pos.store(pos, Release);
    }
    pub fn end(&self) -> u32 {
        self.pos.load(Acquire)
    }
    pub fn at(&self, pos: u32) -> [f32; 2] {
        std::array::from_fn(|i| {
            let x = f32::from_bits(self.data[pos as usize % ROOM][i].load(Relaxed));
            if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 }
        })
    }
}

/// Reads a ring at the pace of the sound, a little behind the one who writes it.
#[allow(dead_code)] // only the module reads this way
#[derive(Default)]
pub struct Reader {
    pos: u32,
    behind: u32,
    synced: bool,
}

#[allow(dead_code)]
impl Reader {
    pub fn restart(&mut self) {
        *self = Self::default();
    }
    /// Gets ready to read `n` frames: returns where they start. Late answers push it further behind.
    pub fn next(&mut self, ring: &Ring, n: u32) -> u32 {
        let end = ring.end();
        let ready = end.wrapping_sub(self.pos) as i32;
        let most = (self.behind + 3 * n).min(ROOM as u32 / 2) as i32;
        if self.synced && ready < n as i32 {
            self.behind = (self.behind + n / 2).min(4 * n);
            self.synced = false;
        }
        if !self.synced || ready > most {
            self.behind = self.behind.max(n);
            self.pos = end.wrapping_sub(self.behind);
            self.synced = true;
        }
        let from = self.pos;
        self.pos = from.wrapping_add(n);
        from
    }
}

/// `{4eb13af7-…}` at the end of a device id, or alone.
pub fn guid_of(id: &str) -> Option<[u32; 4]> {
    let text = id.rsplit('.').next()?.trim_start_matches('{').trim_end_matches('}');
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let n = u128::from_str_radix(&hex, 16).ok()?;
    Some([(n >> 96) as u32, (n >> 64) as u32, (n >> 32) as u32, n as u32])
}

impl Bridge {
    pub fn aim(&self, guid: [u32; 4]) {
        self.target.iter().zip(guid).for_each(|(t, g)| t.store(g, Relaxed));
    }
    #[allow(dead_code)] // the module asks
    pub fn aims_at(&self, guid: [u32; 4]) -> bool {
        self.target.iter().zip(guid).all(|(t, g)| t.load(Relaxed) == g)
    }
}

/// The module, as Windows knows it.
pub const CLSID: GUID = GUID::from_u128(0x7c1a5e0e_3b52_4f0b_9d0e_5a1c0f7be2d4);
/// One bridge for the microphone, one for the headset.
#[allow(dead_code)] // the module only asks about the headset
pub const MIC: usize = 0;
pub const HEADSET: usize = 1;
pub const SIZE: usize = size_of::<[Bridge; 2]>();
pub const FILE: &str = "pont.bin";

pub struct Shared(*const [Bridge; 2]);
// Only atomics behind it.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    /// The file is made by the installer, with the right size and rights.
    pub fn open(path: &Path) -> Option<Self> {
        unsafe {
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
            let file = CreateFileW(&HSTRING::from(path), (GENERIC_READ | GENERIC_WRITE).0, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            let mut size = 0;
            let whole = GetFileSizeEx(file, &mut size).is_ok() && size as usize >= SIZE;
            let map = whole.then(|| CreateFileMappingW(file, None, PAGE_READWRITE, 0, SIZE as u32, None).ok()).flatten();
            let _ = CloseHandle(file);
            let map = map?;
            let view = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, SIZE);
            let _ = CloseHandle(map);
            (!view.Value.is_null()).then(|| Shared(view.Value as *const [Bridge; 2]))
        }
    }
}
impl std::ops::Deref for Shared {
    type Target = [Bridge; 2];
    fn deref(&self) -> &[Bridge; 2] {
        unsafe { &*self.0 }
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        let _ = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.0 as _ }) };
    }
}
