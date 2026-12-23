//! What Windows loads inside the real microphone and the real headset: it hands the sound to Velours
//! and puts the answer in its place, for every program. Without Velours, the sound passes untouched.
//!
//! It runs inside the sound engine of Windows, so it stays tiny: no effect lives here, nothing is
//! allocated while sound passes, and nothing in it can fail loudly. The objects are written by
//! hand because the engine wraps them in its own (COM aggregation), which `windows` cannot do.
#[path = "../../src/bridge.rs"]
mod bridge;

use bridge::{CLSID, HEADSET, Reader, Shared, guid_of};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::{AcqRel, Relaxed}};
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, HINSTANCE, PROPERTYKEY, S_FALSE, S_OK};
use windows::Win32::Media::Audio::Apo::*;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::{CoTaskMemAlloc, IClassFactory, IClassFactory_Vtbl};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

type Raw = *mut c_void;

static OBJECTS: AtomicU32 = AtomicU32::new(0);
static NEXT_ID: AtomicU32 = AtomicU32::new(1);
static MODULE: AtomicU32 = AtomicU32::new(0);
static MODULE_HIGH: AtomicU32 = AtomicU32::new(0);

#[unsafe(no_mangle)]
extern "system" fn DllMain(module: HINSTANCE, _reason: u32, _: Raw) -> BOOL {
    let at = module.0 as usize as u64;
    MODULE.store(at as u32, Relaxed);
    MODULE_HIGH.store((at >> 32) as u32, Relaxed);
    true.into()
}

/// The shared memory sits next to this file.
fn open_bridge() -> Option<Shared> {
    let module = HINSTANCE((((MODULE_HIGH.load(Relaxed) as u64) << 32 | MODULE.load(Relaxed) as u64) as usize) as Raw);
    let mut name = [0u16; 512];
    let n = unsafe { GetModuleFileNameW(Some(module.into()), &mut name) } as usize;
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&name[..n]));
    Shared::open(&path.with_file_name(bridge::FILE)).filter(|b| b[0].version.load(Relaxed) == bridge::VERSION)
}

/// One module in one device. The first five fields are what COM sees.
#[repr(C)]
struct Module {
    own: *const IUnknown_Vtbl,
    apo: *const IAudioProcessingObject_Vtbl,
    rt: *const IAudioProcessingObjectRT_Vtbl,
    setup: *const IAudioProcessingObjectConfiguration_Vtbl,
    effects: *const IAudioSystemEffects_Vtbl,
    count: AtomicU32,
    /// The object of the engine that wraps this one, or this one.
    outer: Raw,
    id: u32,
    /// Windows never sets up and plays at the same time.
    state: UnsafeCell<State>,
}

#[derive(Default)]
struct State {
    guid: Option<[u32; 4]>,
    bridge: Option<Shared>,
    /// Which of the two bridges leads here.
    side: usize,
    channels: usize,
    rate: u32,
    reader: Reader,
    /// How much of the answer is heard, from 0 to 1: it fades in and out.
    share: f32,
    app: Watch,
    owner: Watch,
}

/// Notices when a counter stops.
#[derive(Default)]
struct Watch {
    last: u32,
    still: u32,
}
impl Watch {
    /// Frames since the last change.
    fn still_for(&mut self, value: u32, frames: u32) -> u32 {
        self.still = if value == self.last { self.still.saturating_add(frames) } else { 0 };
        self.last = value;
        self.still
    }
}

impl State {
    fn step(&self, i: usize, to: impl Fn(u32) -> u32) {
        let Some(both) = &self.bridge else { return };
        // Whoever is not the known microphone is, or wants to be, the headset.
        let side = !self.guid.is_some_and(|g| both[0].aims_at(g)) as usize;
        both[side].steps[i].store(to(both[side].steps[i].load(Relaxed)), Relaxed);
    }
    /// `sound` holds whole frames of `channels` samples.
    fn run(&mut self, id: u32, sound: &mut [f32]) {
        let (Some(both), Some(guid)) = (&self.bridge, self.guid) else { return };
        let found = both.iter().position(|b| b.aims_at(guid));
        self.side = found.unwrap_or(self.side);
        let (bridge, headset) = (&both[self.side], self.side == HEADSET);
        let channels = self.channels.max(1);
        let n = (sound.len() / channels) as u32;
        let patience = self.rate / 10;
        // The app answers in stereo: it would throw away the other speakers.
        if headset && channels > 2 {
            return;
        }
        let mine = found.is_some();

        let quiet = self.owner.still_for(bridge.module_beat.load(Relaxed), n) > patience;
        if mine && (quiet || bridge.owner.load(Relaxed) == id) {
            bridge.owner.store(id, Relaxed);
            bridge.rate.store(self.rate, Relaxed);
            bridge.heard.write(sound.chunks_exact(channels).map(|f| if channels == 2 { [f[0], f[1]] } else { [f.iter().sum::<f32>() / channels as f32; 2] }));
            self.owner.last = bridge.module_beat.fetch_add(1, AcqRel).wrapping_add(1);
            self.owner.still = 0;
        }

        // Two modules hear the same voice, but each program plays its own sound: only one is answered.
        let mine = mine && (!headset || bridge.owner.load(Relaxed) == id);
        let alive = self.app.still_for(bridge.app_beat.load(Relaxed), n) < patience && mine;
        if !alive && self.share == 0.0 {
            self.reader.restart();
            return;
        }
        let from = self.reader.next(&bridge.answer, n);
        let step = if alive { 1.0 } else { -1.0 } / (self.rate as f32 * 0.02).max(1.0);
        for (i, frame) in sound.chunks_exact_mut(channels).enumerate() {
            self.share = (self.share + step).clamp(0.0, 1.0);
            let [l, r] = bridge.answer.at(from.wrapping_add(i as u32));
            let last = channels - 1;
            for (c, x) in frame.iter_mut().enumerate() {
                let y = if last == 0 { (l + r) * 0.5 } else if c % 2 == 0 { l } else { r };
                *x += (y - *x) * self.share;
            }
        }
    }
}

/// From the address COM holds back to the module: `N` pointers further.
unsafe fn module<'a, const N: usize>(this: Raw) -> &'a Module {
    unsafe { &*(this as *const *const c_void).sub(N).cast::<Module>() }
}

unsafe extern "system" fn own_query(this: Raw, iid: *const GUID, out: *mut Raw) -> HRESULT {
    unsafe {
        if iid.is_null() || out.is_null() {
            return E_POINTER;
        }
        let first = this as *mut *const c_void;
        let at = match *iid {
            IUnknown::IID => 0,
            IAudioProcessingObject::IID => 1,
            IAudioProcessingObjectRT::IID => 2,
            IAudioProcessingObjectConfiguration::IID => 3,
            IAudioSystemEffects::IID => 4,
            _ => {
                *out = std::ptr::null_mut();
                return E_NOINTERFACE;
            }
        };
        let found = first.add(at) as Raw;
        *out = found;
        ((**(found as *const *const IUnknown_Vtbl)).AddRef)(found);
        S_OK
    }
}
unsafe extern "system" fn own_add(this: Raw) -> u32 {
    unsafe { module::<0>(this).count.fetch_add(1, AcqRel) + 1 }
}
unsafe extern "system" fn own_release(this: Raw) -> u32 {
    unsafe {
        let left = module::<0>(this).count.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut Module));
            OBJECTS.fetch_sub(1, AcqRel);
        }
        left
    }
}
unsafe extern "system" fn query<const N: usize>(this: Raw, iid: *const GUID, out: *mut Raw) -> HRESULT {
    unsafe {
        let outer = module::<N>(this).outer;
        ((**(outer as *const *const IUnknown_Vtbl)).QueryInterface)(outer, iid, out)
    }
}
unsafe extern "system" fn add<const N: usize>(this: Raw) -> u32 {
    unsafe {
        let outer = module::<N>(this).outer;
        ((**(outer as *const *const IUnknown_Vtbl)).AddRef)(outer)
    }
}
unsafe extern "system" fn release<const N: usize>(this: Raw) -> u32 {
    unsafe {
        let outer = module::<N>(this).outer;
        ((**(outer as *const *const IUnknown_Vtbl)).Release)(outer)
    }
}
const fn unknown<const N: usize>() -> IUnknown_Vtbl {
    IUnknown_Vtbl { QueryInterface: query::<N>, AddRef: add::<N>, Release: release::<N> }
}

unsafe extern "system" fn reset(_: Raw) -> HRESULT {
    S_OK
}
unsafe extern "system" fn latency(_: Raw, out: *mut i64) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = 0 };
    S_OK
}
unsafe extern "system" fn registration(_: Raw, out: *mut *mut APO_REG_PROPERTIES) -> HRESULT {
    unsafe {
        if out.is_null() {
            return E_POINTER;
        }
        let p = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()) as *mut APO_REG_PROPERTIES;
        *out = p;
        if p.is_null() {
            return E_OUTOFMEMORY;
        }
        p.write_bytes(0, 1);
        (*p).clsid = CLSID;
        (*p).Flags = APO_FLAG(APO_FLAG_DEFAULT.0 | APO_FLAG_INPLACE.0);
        "Velours".encode_utf16().enumerate().for_each(|(i, c)| (*p).szFriendlyName[i] = c);
        (*p).u32MajorVersion = 1;
        (*p).u32MinInputConnections = 1;
        (*p).u32MaxInputConnections = 1;
        (*p).u32MinOutputConnections = 1;
        (*p).u32MaxOutputConnections = 1;
        (*p).u32MaxInstances = u32::MAX;
        (*p).u32NumAPOInterfaces = 1;
        (*p).iidAPOInterfaceList[0] = IAudioProcessingObject::IID;
        S_OK
    }
}

/// Which device this is. Without an answer, the voice passes untouched.
unsafe extern "system" fn initialize(this: Raw, size: u32, data: *const u8) -> HRESULT {
    unsafe {
        let state = &mut *module::<1>(this).state.get();
        if data.is_null() || (size as usize) < size_of::<APOInitSystemEffects>() {
            return if size == 0 { S_OK } else { E_INVALIDARG };
        }
        // The later forms of this structure begin the same way.
        let init = &*(data as *const APOInitSystemEffects);
        const ENDPOINT_GUID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 4 };
        if let Some(store) = init.pAPOEndpointProperties.as_ref()
            && let Ok(mut value) = store.GetValue(&ENDPOINT_GUID)
        {
            state.guid = text(&value).and_then(|t| guid_of(&t));
            let _ = PropVariantClear(&mut value);
        }
        state.bridge = open_bridge();
        state.step(0, |n| n + 1);
        if let Some(guid) = state.guid {
            state.step(1, |n| n + 1);
            state.step(6, |_| guid[0]);
        }
        S_OK
    }
}
unsafe fn text(value: &PROPVARIANT) -> Option<String> {
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_LPWSTR).then(|| inner.Anonymous.pwszVal.to_string().ok()).flatten()
    }
}

/// Channels and rate, if the sound comes as plain floats.
unsafe fn floats(format: Raw) -> Option<(usize, u32)> {
    unsafe {
        const FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
        let format = IAudioMediaType::from_raw_borrowed(&format)?;
        let mut f = UNCOMPRESSEDAUDIOFORMAT::default();
        format.GetUncompressedAudioFormat(&mut f).ok()?;
        (f.guidFormatType == FLOAT && f.dwBytesPerSampleContainer == 4 && (1..=8).contains(&f.dwSamplesPerFrame))
            .then_some((f.dwSamplesPerFrame as usize, f.fFramesPerSecond as u32))
    }
}
unsafe extern "system" fn accepts(this: Raw, other: Raw, wanted: Raw, out: *mut Raw) -> HRESULT {
    unsafe {
        if wanted.is_null() || out.is_null() {
            return E_POINTER;
        }
        *out = std::ptr::null_mut();
        let Some(format) = floats(wanted) else {
            (*module::<1>(this).state.get()).step(2, |n| n + 1);
            return APOERR_FORMAT_NOT_SUPPORTED;
        };
        if !other.is_null() && floats(other) != Some(format) {
            // Suggest the format of the other side, if it will do.
            if floats(other).is_none() {
                return APOERR_FORMAT_NOT_SUPPORTED;
            }
            ((**(other as *const *const IUnknown_Vtbl)).AddRef)(other);
            *out = other;
            return S_FALSE;
        }
        ((**(wanted as *const *const IUnknown_Vtbl)).AddRef)(wanted);
        *out = wanted;
        S_OK
    }
}
unsafe extern "system" fn channel_count(this: Raw, out: *mut u32) -> HRESULT {
    unsafe {
        if out.is_null() {
            return E_POINTER;
        }
        *out = (*module::<1>(this).state.get()).channels as u32;
        S_OK
    }
}

unsafe extern "system" fn lock(this: Raw, ins: u32, input: *const *const APO_CONNECTION_DESCRIPTOR, outs: u32, output: *const *const APO_CONNECTION_DESCRIPTOR) -> HRESULT {
    unsafe {
        if ins != 1 || outs != 1 {
            return APOERR_NUM_CONNECTIONS_INVALID;
        }
        if input.is_null() || output.is_null() || (*input).is_null() || (*output).is_null() {
            return E_POINTER;
        }
        let of = |d: *const APO_CONNECTION_DESCRIPTOR| (*d).pFormat.as_ref().and_then(|f| floats(f.as_raw()));
        let (Some(a), Some(b)) = (of(*input), of(*output)) else { return APOERR_FORMAT_NOT_SUPPORTED };
        if a != b {
            return APOERR_FORMAT_NOT_SUPPORTED;
        }
        let state = &mut *module::<3>(this).state.get();
        (state.channels, state.rate) = a;
        state.reader.restart();
        state.share = 0.0;
        state.step(3, |n| n + 1);
        state.step(4, |_| a.0 as u32);
        // Both count as stopped until they move.
        (state.app.still, state.owner.still) = (u32::MAX, u32::MAX);
        if let (Some(both), Some(guid)) = (&state.bridge, state.guid) {
            state.side = both.iter().position(|b| b.aims_at(guid)).unwrap_or(0);
            let b = &both[state.side];
            (state.app.last, state.owner.last) = (b.app_beat.load(Relaxed), b.module_beat.load(Relaxed));
        }
        S_OK
    }
}
unsafe extern "system" fn unlock(_: Raw) -> HRESULT {
    S_OK
}

unsafe extern "system" fn process(this: Raw, ins: u32, input: *const *const APO_CONNECTION_PROPERTY, outs: u32, output: *mut *mut APO_CONNECTION_PROPERTY) {
    unsafe {
        if ins != 1 || outs != 1 {
            return;
        }
        let me = module::<2>(this);
        let state = &mut *me.state.get();
        let (from, to) = (&**input, &mut **output);
        state.step(5, |n| n.wrapping_add(1));
        let samples = from.u32ValidFrameCount as usize * state.channels.max(1);
        to.u32ValidFrameCount = from.u32ValidFrameCount;
        to.u32BufferFlags = from.u32BufferFlags;
        if from.u32BufferFlags != BUFFER_VALID && from.u32BufferFlags != BUFFER_SILENT || from.pBuffer == 0 || to.pBuffer == 0 {
            return;
        }
        let out = to.pBuffer as *mut f32;
        if from.u32BufferFlags == BUFFER_SILENT {
            out.write_bytes(0, samples);
        } else if from.pBuffer != to.pBuffer {
            std::ptr::copy(from.pBuffer as *const f32, out, samples);
        }
        state.run(me.id, std::slice::from_raw_parts_mut(out, samples));
        to.u32BufferFlags = BUFFER_VALID;
    }
}
unsafe extern "system" fn same_frames(_: Raw, frames: u32) -> u32 {
    frames
}

static OWN: IUnknown_Vtbl = IUnknown_Vtbl { QueryInterface: own_query, AddRef: own_add, Release: own_release };
static APO: IAudioProcessingObject_Vtbl = IAudioProcessingObject_Vtbl {
    base__: unknown::<1>(),
    Reset: reset,
    GetLatency: latency,
    GetRegistrationProperties: registration,
    Initialize: initialize,
    IsInputFormatSupported: accepts,
    IsOutputFormatSupported: accepts,
    GetInputChannelCount: channel_count,
};
static RT: IAudioProcessingObjectRT_Vtbl =
    IAudioProcessingObjectRT_Vtbl { base__: unknown::<2>(), APOProcess: process, CalcInputFrames: same_frames, CalcOutputFrames: same_frames };
static SETUP: IAudioProcessingObjectConfiguration_Vtbl = IAudioProcessingObjectConfiguration_Vtbl { base__: unknown::<3>(), LockForProcess: lock, UnlockForProcess: unlock };
static EFFECTS: IAudioSystemEffects_Vtbl = IAudioSystemEffects_Vtbl { base__: unknown::<4>() };

/// The factory is a constant: it is never counted nor freed.
#[repr(transparent)]
struct Factory(*const IClassFactory_Vtbl);
unsafe impl Sync for Factory {}
static FACTORY: Factory = Factory(&FACTORY_TABLE);
static FACTORY_TABLE: IClassFactory_Vtbl = IClassFactory_Vtbl {
    base__: IUnknown_Vtbl { QueryInterface: factory_query, AddRef: factory_count, Release: factory_count },
    CreateInstance: create,
    LockServer: factory_lock,
};
unsafe extern "system" fn factory_query(this: Raw, iid: *const GUID, out: *mut Raw) -> HRESULT {
    unsafe {
        if iid.is_null() || out.is_null() {
            return E_POINTER;
        }
        let known = *iid == IUnknown::IID || *iid == IClassFactory::IID;
        *out = if known { this } else { std::ptr::null_mut() };
        if known { S_OK } else { E_NOINTERFACE }
    }
}
unsafe extern "system" fn factory_count(_: Raw) -> u32 {
    1
}
unsafe extern "system" fn factory_lock(_: Raw, on: BOOL) -> HRESULT {
    if on.as_bool() { OBJECTS.fetch_add(1, AcqRel) } else { OBJECTS.fetch_sub(1, AcqRel) };
    S_OK
}
unsafe extern "system" fn create(_: Raw, outer: Raw, iid: *const GUID, out: *mut Raw) -> HRESULT {
    unsafe {
        if iid.is_null() || out.is_null() {
            return E_POINTER;
        }
        *out = std::ptr::null_mut();
        if !outer.is_null() && *iid != IUnknown::IID {
            return E_NOINTERFACE;
        }
        let me = Box::into_raw(Box::new(Module {
            own: &OWN,
            apo: &APO,
            rt: &RT,
            setup: &SETUP,
            effects: &EFFECTS,
            count: AtomicU32::new(1),
            outer,
            id: std::process::id() ^ NEXT_ID.fetch_add(1, Relaxed) << 20,
            state: UnsafeCell::default(),
        }));
        OBJECTS.fetch_add(1, AcqRel);
        if outer.is_null() {
            (*me).outer = me as Raw;
        }
        let found = own_query(me as Raw, iid, out);
        own_release(me as Raw);
        found
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut Raw) -> HRESULT {
    unsafe {
        if class.is_null() || out.is_null() {
            return E_POINTER;
        }
        if *class != CLSID {
            *out = std::ptr::null_mut();
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        factory_query(&FACTORY as *const Factory as Raw, iid, out)
    }
}
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Relaxed) == 0 { S_OK } else { S_FALSE }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::ManuallyDrop;
    use std::sync::Mutex;
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    use windows::core::{Ref, implement};

    #[implement(IAudioMediaType)]
    struct Format(u32, u32, bool);
    impl IAudioMediaType_Impl for Format_Impl {
        fn IsCompressedFormat(&self) -> windows::core::Result<BOOL> {
            Ok(false.into())
        }
        fn IsEqual(&self, _: Ref<IAudioMediaType>) -> windows::core::Result<u32> {
            Ok(0)
        }
        fn GetAudioFormat(&self) -> *mut WAVEFORMATEX {
            std::ptr::null_mut()
        }
        fn GetUncompressedAudioFormat(&self, out: *mut UNCOMPRESSEDAUDIOFORMAT) -> windows::core::Result<()> {
            let kind = if self.2 { 3 } else { 1 };
            unsafe {
                *out = UNCOMPRESSEDAUDIOFORMAT {
                    guidFormatType: GUID::from_u128((kind << 96) | 0x0000_0010_8000_00aa00389b71),
                    dwSamplesPerFrame: self.0,
                    dwBytesPerSampleContainer: 4,
                    dwValidBitsPerSample: 32,
                    fFramesPerSecond: self.1 as f32,
                    dwChannelMask: 0,
                }
            };
            Ok(())
        }
    }

    const MIC: &str = "{0.0.1.00000000}.{4eb13af7-598e-4a28-abec-e69f9f931ab3}";
    /// One shared file for all the tests.
    static ALONE: Mutex<()> = Mutex::new(());

    fn app_side() -> Shared {
        let path = std::env::current_exe().unwrap().with_file_name(bridge::FILE);
        std::fs::write(&path, vec![0u8; bridge::SIZE]).unwrap();
        let b = Shared::open(&path).unwrap();
        b[0].version.store(bridge::VERSION, Relaxed);
        b[0].aim(guid_of(MIC).unwrap());
        b
    }

    struct Playing {
        rt: IAudioProcessingObjectRT,
        setup: IAudioProcessingObjectConfiguration,
        channels: usize,
        t: u32,
    }
    impl Playing {
        fn new(channels: u32) -> Self {
            unsafe {
                let mut raw = std::ptr::null_mut();
                let mut factory = std::ptr::null_mut();
                DllGetClassObject(&CLSID, &IClassFactory::IID, &mut factory).unwrap();
                let factory = IClassFactory::from_raw(factory);
                create(factory.as_raw(), std::ptr::null_mut(), &IUnknown::IID, &mut raw).unwrap();
                let own = IUnknown::from_raw(raw);
                let state = &mut *module::<0>(raw).state.get();
                (state.guid, state.bridge) = (guid_of(MIC), open_bridge());
                assert!(state.bridge.is_some());
                let apo: IAudioProcessingObject = own.cast().unwrap();
                let _: IAudioSystemEffects = apo.cast().unwrap();
                let good: IAudioMediaType = Format(channels, 48_000, true).into();
                let whole: IAudioMediaType = Format(channels, 48_000, false).into();
                assert_eq!(apo.IsInputFormatSupported(None, &good).unwrap(), good);
                assert!(apo.IsInputFormatSupported(None, &whole).is_err());
                let d = APO_CONNECTION_DESCRIPTOR { u32MaxFrameCount: 480, pFormat: ManuallyDrop::new(Some(good.clone())), ..Default::default() };
                let setup: IAudioProcessingObjectConfiguration = apo.cast().unwrap();
                setup.LockForProcess(&[&d], &[&d]).unwrap();
                assert_eq!(apo.GetInputChannelCount().unwrap(), channels);
                let p = apo.GetRegistrationProperties().unwrap();
                assert_eq!((*p).clsid, CLSID);
                Playing { rt: apo.cast().unwrap(), setup, channels: channels as usize, t: 0 }
            }
        }
        /// One block of a ramp, so that every sample says where it comes from. Returns the first channel.
        fn block(&mut self, n: usize, in_place: bool) -> (Vec<f32>, Vec<f32>) {
            let input: Vec<f32> = (0..n).flat_map(|i| vec![(self.t as usize + i) as f32 * 1e-5; self.channels]).collect();
            self.t += n as u32;
            let (mut a, mut b) = (input.clone(), vec![9.0f32; input.len()]);
            let out = if in_place { a.as_mut_ptr() } else { b.as_mut_ptr() };
            let from = APO_CONNECTION_PROPERTY { pBuffer: a.as_ptr() as usize, u32ValidFrameCount: n as u32, u32BufferFlags: BUFFER_VALID, u32Signature: 0 };
            let mut to = APO_CONNECTION_PROPERTY { pBuffer: out as usize, ..Default::default() };
            unsafe { self.rt.APOProcess(1, &(&from as *const _), 1, &mut (&mut to as *mut _)) };
            assert_eq!((to.u32ValidFrameCount, to.u32BufferFlags), (n as u32, BUFFER_VALID));
            let first = |v: &[f32]| v.iter().step_by(self.channels).copied().collect::<Vec<_>>();
            (first(&input), first(if in_place { &a } else { &b }))
        }
    }
    impl Drop for Playing {
        fn drop(&mut self) {
            unsafe { self.setup.UnlockForProcess().unwrap() };
        }
    }

    /// The app: turns everything upside down, so that its answer cannot be mistaken.
    fn answer(b: &Shared, seen: &mut u32) {
        let end = b[0].heard.end();
        b[0].answer.write((0..end.wrapping_sub(*seen)).map(|i| b[0].heard.at(seen.wrapping_add(i)).map(|x| -x)));
        *seen = end;
        b[0].app_beat.fetch_add(1, Relaxed);
    }

    #[test]
    fn the_voice_passes_untouched_without_the_app() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let b = app_side();
        for (channels, in_place) in [(1, true), (2, false)] {
            let mut m = Playing::new(channels);
            for _ in 0..50 {
                let (before, after) = m.block(480, in_place);
                assert_eq!(before, after);
            }
        }
        assert!(b[0].heard.end() > 0, "the app can listen");
        assert_eq!(OBJECTS.load(Relaxed), 0, "nothing is left behind");
    }

    #[test]
    fn the_answer_replaces_the_voice_then_gives_it_back() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        for (channels, n) in [(1, 480), (2, 480), (1, 128)] {
            let b = app_side();
            let (mut m, mut seen) = (Playing::new(channels), 0);
            for k in 0..200 {
                let (before, after) = m.block(n, true);
                answer(&b, &mut seen);
                if k > 3 + 1200 / n {
                    // The previous block, upside down, without a hole.
                    for (x, y) in before.iter().zip(&after) {
                        assert!((-y - (x - n as f32 * 1e-5)).abs() < 2e-6, "{channels} channels: {y} for {x}");
                    }
                }
            }
            let mut back = 0;
            for k in 0..200 {
                let (before, after) = m.block(n, true);
                back = if before == after { back } else { k + 1 };
            }
            let ms = back * n / 48;
            assert!((50..200).contains(&ms), "the real voice came back after {ms} ms");
        }
    }

    #[test]
    fn a_late_app_is_waited_for() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let b = app_side();
        let (mut m, mut seen, mut jumps, mut last) = (Playing::new(1), 0, 0, 0.0);
        for k in 0..400 {
            let (_, after) = m.block(480, true);
            // One block out of 7 is answered a whole period late.
            if k % 7 != 0 {
                answer(&b, &mut seen);
            }
            for y in after {
                jumps += (k > 40 && (y - last + 1e-5f32).abs() > 2e-6 * (1.0 + y.abs())) as u32;
                last = y;
            }
        }
        assert_eq!(jumps, 0, "it settles further behind, and then has no holes");
    }

    #[test]
    fn another_microphone_is_left_alone() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let b = app_side();
        b[0].aim([1, 2, 3, 4]);
        let mut m = Playing::new(1);
        for _ in 0..50 {
            b[0].app_beat.fetch_add(1, Relaxed);
            let (before, after) = m.block(480, true);
            assert_eq!(before, after);
        }
        assert_eq!(b[0].heard.end(), 0);
    }

    #[test]
    fn two_modules_do_not_write_twice() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let b = app_side();
        let (mut one, mut two) = (Playing::new(1), Playing::new(1));
        for _ in 0..50 {
            one.block(480, true);
            two.block(480, true);
        }
        assert!((49 * 480..=51 * 480).contains(&b[0].heard.end()), "{}", b[0].heard.end() / 480);
        drop(one);
        let before = b[0].heard.end();
        (0..50).for_each(|_| drop(two.block(480, true)));
        assert!(b[0].heard.end() - before > 30 * 480, "the other one takes over");
    }

    /// Two programs, or one in 7.1: only what the app can answer for is replaced, and in stereo.
    #[test]
    fn the_headset_keeps_its_sides_and_its_programs() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let b = app_side();
        b[0].aim([0; 4]);
        b[HEADSET].aim(guid_of(MIC).unwrap());
        let (mut one, mut two, mut wide, mut seen) = (Playing::new(2), Playing::new(2), Playing::new(8), 0);
        for k in 0..100 {
            let (before, after) = one.block(480, true);
            let end = b[HEADSET].heard.end();
            // Left goes quiet, right is turned upside down: neither may leak into the other.
            b[HEADSET].answer.write((0..end.wrapping_sub(seen)).map(|i| [0.0, -b[HEADSET].heard.at(seen.wrapping_add(i))[1]]));
            seen = end;
            b[HEADSET].app_beat.fetch_add(1, Relaxed);
            for other in [&mut two, &mut wide] {
                let (before, after) = other.block(480, true);
                assert_eq!(before, after, "another sound must stay what it is");
            }
            if k > 6 {
                assert!(before != after && after.iter().all(|x| *x == 0.0));
            }
        }
        assert_eq!(b[0].heard.end(), 0, "nothing goes to the microphone");
        assert_eq!(b[HEADSET].heard.end(), 100 * 480, "a single one writes");
    }

    /// The engine wraps the module in an object of its own.
    #[test]
    fn can_be_wrapped() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        #[repr(C)]
        struct Outer(*const IUnknown_Vtbl, AtomicU32, Raw);
        unsafe extern "system" fn q(this: Raw, iid: *const GUID, out: *mut Raw) -> HRESULT {
            unsafe {
                let me = &*(this as *const Outer);
                if *iid == IUnknown::IID {
                    me.1.fetch_add(1, Relaxed);
                    *out = this;
                    return S_OK;
                }
                own_query(me.2, iid, out)
            }
        }
        unsafe extern "system" fn a(this: Raw) -> u32 {
            unsafe { (*(this as *const Outer)).1.fetch_add(1, Relaxed) + 1 }
        }
        unsafe extern "system" fn r(this: Raw) -> u32 {
            unsafe { (*(this as *const Outer)).1.fetch_sub(1, Relaxed) - 1 }
        }
        static TABLE: IUnknown_Vtbl = IUnknown_Vtbl { QueryInterface: q, AddRef: a, Release: r };
        let mut outer = Outer(&TABLE, AtomicU32::new(1), std::ptr::null_mut());
        unsafe {
            let at = &mut outer as *mut Outer as Raw;
            let mut inner = std::ptr::null_mut();
            assert_eq!(create(std::ptr::null_mut(), at, &IAudioProcessingObject::IID, &mut inner), E_NOINTERFACE);
            create(std::ptr::null_mut(), at, &IUnknown::IID, &mut inner).unwrap();
            outer.2 = inner;
            let mut apo = std::ptr::null_mut();
            q(at, &IAudioProcessingObject::IID, &mut apo).unwrap();
            let apo = IAudioProcessingObject::from_raw(apo);
            assert_eq!(outer.1.load(Relaxed), 2, "the wrapper counts for both");
            assert_eq!(apo.cast::<IUnknown>().unwrap().as_raw(), at, "and answers for both");
            assert_eq!(apo.GetLatency().unwrap(), 0);
            drop(apo);
            assert_eq!(outer.1.load(Relaxed), 1);
            assert_eq!(own_release(inner), 0);
        }
        assert_eq!(OBJECTS.load(Relaxed), 0);
    }
}
