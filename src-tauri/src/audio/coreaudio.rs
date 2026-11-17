//! Core Audio process tap (macOS 14.2+).
//!
//! YouTube Music's sound is produced by YTAmp's WebKit GPU helper process. We
//! create a process tap on that helper with `CATapMutedWhenTapped`, so while we
//! read the tap its normal output is muted. A private aggregate device combines
//! the tap (input) with the current default output device (output); its IO
//! callback runs the equalizer and plays the result.
//!
//! The tap only mutes the original while it is being read, so if our callback
//! stops for any reason the helper's own output comes back.

#![allow(non_upper_case_globals)]

use super::dsp::{Equalizer, Params, VisRing};
use objc2::{
    msg_send,
    rc::{autoreleasepool, Allocated, Retained},
    runtime::{AnyClass, AnyObject, Bool},
};
use std::{
    cell::UnsafeCell,
    ffi::{c_void, CString},
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        Arc, OnceLock,
    },
    time::Instant,
};

type OSStatus = i32;
pub type AudioObjectID = u32;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | (s[3] as u32)
}

const SYSTEM_OBJECT: AudioObjectID = 1;
const SCOPE_GLOBAL: u32 = fourcc(b"glob");
const SCOPE_INPUT: u32 = fourcc(b"inpt");
const ELEMENT_MAIN: u32 = 0;
const PROCESS_OBJECT_LIST: u32 = fourcc(b"prs#");
const PROCESS_PID: u32 = fourcc(b"ppid");
const DEFAULT_OUTPUT_DEVICE: u32 = fourcc(b"dOut");
const DEVICE_UID: u32 = fourcc(b"uid ");
const NOMINAL_SAMPLE_RATE: u32 = fourcc(b"nsrt");
const DEVICE_STREAMS: u32 = fourcc(b"stm#");
const IOPROC_STREAM_USAGE: u32 = fourcc(b"suse");

#[repr(C)]
struct AudioBuffer {
    channels: u32,
    bytes: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    count: u32,
    buffers: [AudioBuffer; 1],
}

type IoProc = unsafe extern "C" fn(
    AudioObjectID,
    *const c_void,
    *const AudioBufferList,
    *const c_void,
    *mut AudioBufferList,
    *const c_void,
    *mut c_void,
) -> OSStatus;

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        id: AudioObjectID,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        out_size: *mut u32,
    ) -> OSStatus;
    fn AudioObjectGetPropertyData(
        id: AudioObjectID,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        io_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;
    fn AudioObjectSetPropertyData(
        id: AudioObjectID,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> OSStatus;
    fn AudioHardwareCreateProcessTap(description: *mut AnyObject, out_tap: *mut AudioObjectID) -> OSStatus;
    fn AudioHardwareDestroyProcessTap(tap: AudioObjectID) -> OSStatus;
    fn AudioHardwareCreateAggregateDevice(description: *const c_void, out_device: *mut AudioObjectID) -> OSStatus;
    fn AudioHardwareDestroyAggregateDevice(device: AudioObjectID) -> OSStatus;
    fn AudioDeviceCreateIOProcID(
        device: AudioObjectID,
        proc_: IoProc,
        client_data: *mut c_void,
        out_id: *mut *mut c_void,
    ) -> OSStatus;
    fn AudioDeviceDestroyIOProcID(device: AudioObjectID, id: *mut c_void) -> OSStatus;
    fn AudioDeviceStart(device: AudioObjectID, id: *mut c_void) -> OSStatus;
    fn AudioDeviceStop(device: AudioObjectID, id: *mut c_void) -> OSStatus;
}

extern "C" {
    /// libSystem: the app a helper process (such as a WebKit XPC service)
    /// works for.
    fn responsibility_get_pid_responsible_for_pid(pid: i32) -> i32;
}

fn addr(selector: u32, scope: u32) -> Address {
    Address { selector, scope, element: ELEMENT_MAIN }
}

fn get_u32(id: AudioObjectID, selector: u32, scope: u32) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = 4u32;
    let a = addr(selector, scope);
    let status = unsafe {
        AudioObjectGetPropertyData(id, &a, 0, std::ptr::null(), &mut size, &mut value as *mut u32 as *mut c_void)
    };
    (status == 0).then_some(value)
}

fn get_f64(id: AudioObjectID, selector: u32, scope: u32) -> Option<f64> {
    let mut value: f64 = 0.0;
    let mut size = 8u32;
    let a = addr(selector, scope);
    let status = unsafe {
        AudioObjectGetPropertyData(id, &a, 0, std::ptr::null(), &mut size, &mut value as *mut f64 as *mut c_void)
    };
    (status == 0).then_some(value)
}

fn get_ids(id: AudioObjectID, selector: u32, scope: u32) -> Vec<AudioObjectID> {
    let a = addr(selector, scope);
    let mut size = 0u32;
    unsafe {
        if AudioObjectGetPropertyDataSize(id, &a, 0, std::ptr::null(), &mut size) != 0 || size == 0 {
            return Vec::new();
        }
        let mut ids = vec![0u32; size as usize / 4];
        if AudioObjectGetPropertyData(id, &a, 0, std::ptr::null(), &mut size, ids.as_mut_ptr() as *mut c_void) != 0 {
            return Vec::new();
        }
        ids.truncate(size as usize / 4);
        ids
    }
}

/// An owned CFString property (Core Audio returns +1 references).
fn get_string(id: AudioObjectID, selector: u32) -> Option<Retained<AnyObject>> {
    let mut value: *mut AnyObject = std::ptr::null_mut();
    let mut size = std::mem::size_of::<*mut AnyObject>() as u32;
    let a = addr(selector, SCOPE_GLOBAL);
    let status = unsafe {
        AudioObjectGetPropertyData(id, &a, 0, std::ptr::null(), &mut size, &mut value as *mut _ as *mut c_void)
    };
    if status != 0 {
        return None;
    }
    unsafe { Retained::from_raw(value) }
}

/// Core Audio process objects for the helper processes (WebKit's GPU and
/// content processes) working for this app. Our own process is excluded: it
/// plays the processed audio and must not be tapped.
pub fn helper_process_objects() -> Vec<AudioObjectID> {
    let me = std::process::id() as i32;
    let mut ids: Vec<AudioObjectID> = get_ids(SYSTEM_OBJECT, PROCESS_OBJECT_LIST, SCOPE_GLOBAL)
        .into_iter()
        .filter(|&obj| {
            let Some(pid) = get_u32(obj, PROCESS_PID, SCOPE_GLOBAL).map(|p| p as i32) else {
                return false;
            };
            pid != me && unsafe { responsibility_get_pid_responsible_for_pid(pid) } == me
        })
        .collect();
    ids.sort_unstable();
    ids
}

pub fn default_output_device() -> Option<AudioObjectID> {
    get_u32(SYSTEM_OBJECT, DEFAULT_OUTPUT_DEVICE, SCOPE_GLOBAL).filter(|&d| d != 0)
}

pub fn tapping_supported() -> bool {
    AnyClass::get(c"CATapDescription").is_some()
}

// --- Objective-C helpers ------------------------------------------------------

fn ns_string(s: &str) -> Retained<AnyObject> {
    let c = CString::new(s).unwrap_or_default();
    unsafe { msg_send![objc2::class!(NSString), stringWithUTF8String: c.as_ptr()] }
}

fn ns_u32(v: u32) -> Retained<AnyObject> {
    unsafe { msg_send![objc2::class!(NSNumber), numberWithUnsignedInt: v] }
}

fn ns_bool(v: bool) -> Retained<AnyObject> {
    unsafe { msg_send![objc2::class!(NSNumber), numberWithBool: Bool::new(v)] }
}

fn ns_array(items: &[&AnyObject]) -> Retained<AnyObject> {
    let ptrs: Vec<*const AnyObject> = items.iter().map(|o| *o as *const AnyObject).collect();
    unsafe { msg_send![objc2::class!(NSArray), arrayWithObjects: ptrs.as_ptr(), count: ptrs.len()] }
}

fn ns_dict(pairs: &[(&str, &AnyObject)]) -> Retained<AnyObject> {
    unsafe {
        let dict: Retained<AnyObject> = msg_send![objc2::class!(NSMutableDictionary), dictionary];
        for (key, value) in pairs {
            let key = ns_string(key);
            let _: () = msg_send![&*dict, setObject: *value, forKey: &*key];
        }
        dict
    }
}

// --- Real-time side -------------------------------------------------------------

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn clock_ms() -> u64 {
    now_ms()
}

/// Health counters the manager reads to detect a stalled or silent tap.
#[derive(Default)]
pub struct Stats {
    pub last_callback_ms: AtomicU64,
    pub last_sound_ms: AtomicU64,
    pub callbacks: AtomicU64,
    pub peak: AtomicU32,
}

struct Context {
    params: Arc<Params>,
    vis: Arc<VisRing>,
    stats: Arc<Stats>,
    /// Index of the tap's stream among the aggregate's input streams.
    tap_index: usize,
    /// Only touched by the IO thread.
    eq: UnsafeCell<Equalizer>,
}

unsafe extern "C" fn io_proc(
    _device: AudioObjectID,
    _now: *const c_void,
    input: *const AudioBufferList,
    _input_time: *const c_void,
    output: *mut AudioBufferList,
    _output_time: *const c_void,
    client: *mut c_void,
) -> OSStatus {
    let ctx = &*(client as *const Context);
    let now = now_ms();
    ctx.stats.last_callback_ms.store(now, Ordering::Relaxed);
    ctx.stats.callbacks.fetch_add(1, Ordering::Relaxed);

    // Silence every output buffer first; only the first one gets our audio.
    let outputs: &mut [AudioBuffer] = if output.is_null() {
        &mut []
    } else {
        std::slice::from_raw_parts_mut((*output).buffers.as_mut_ptr(), (*output).count as usize)
    };
    for b in outputs.iter_mut() {
        if !b.data.is_null() {
            std::ptr::write_bytes(b.data as *mut u8, 0, b.bytes as usize);
        }
    }
    if input.is_null() {
        return 0;
    }
    let inputs = std::slice::from_raw_parts((*input).buffers.as_ptr(), (*input).count as usize);
    let (Some(tap), Some(out)) = (inputs.get(ctx.tap_index), outputs.first_mut()) else {
        return 0;
    };
    if tap.data.is_null() || out.data.is_null() || tap.channels == 0 || out.channels == 0 {
        return 0;
    }
    let in_ch = tap.channels as usize;
    let out_ch = out.channels as usize;
    let frames = (tap.bytes as usize / 4 / in_ch).min(out.bytes as usize / 4 / out_ch);
    let src = std::slice::from_raw_parts(tap.data as *const f32, frames * in_ch);
    let dst = std::slice::from_raw_parts_mut(out.data as *mut f32, frames * out_ch);

    let eq = &mut *ctx.eq.get();
    eq.sync(&ctx.params);
    let mut peak = 0f32;
    for i in 0..frames {
        let mut l = src[i * in_ch];
        let mut r = if in_ch > 1 { src[i * in_ch + 1] } else { l };
        peak = peak.max(l.abs()).max(r.abs());
        eq.process(&mut l, &mut r);
        if out_ch == 1 {
            dst[i] = (l + r) * 0.5;
        } else {
            dst[i * out_ch] = l;
            dst[i * out_ch + 1] = r;
        }
        ctx.vis.push((l + r) * 0.5);
    }
    ctx.stats.peak.store(peak.to_bits(), Ordering::Relaxed);
    if peak > 1e-5 {
        ctx.stats.last_sound_ms.store(now, Ordering::Relaxed);
    }
    0
}

// --- Engine ---------------------------------------------------------------------

/// A running tap + aggregate device. Dropping it stops everything and the
/// tapped processes play normally again.
pub struct Engine {
    pub targets: Vec<AudioObjectID>,
    pub output: AudioObjectID,
    pub sample_rate: f64,
    tap: AudioObjectID,
    aggregate: AudioObjectID,
    proc_id: *mut c_void,
    context: *mut Context,
}

// The raw pointers are only used for teardown, which may run on any thread.
unsafe impl Send for Engine {}

impl Engine {
    pub fn start(
        targets: Vec<AudioObjectID>,
        output: AudioObjectID,
        params: Arc<Params>,
        vis: Arc<VisRing>,
        stats: Arc<Stats>,
    ) -> Result<Engine, String> {
        autoreleasepool(|_| unsafe { Self::start_inner(targets, output, params, vis, stats) })
    }

    unsafe fn start_inner(
        targets: Vec<AudioObjectID>,
        output: AudioObjectID,
        params: Arc<Params>,
        vis: Arc<VisRing>,
        stats: Arc<Stats>,
    ) -> Result<Engine, String> {
        let class = AnyClass::get(c"CATapDescription").ok_or("process taps need macOS 14.2 or later")?;

        // 1. Tap description: stereo mix of our helpers, muted while we read it.
        let numbers: Vec<Retained<AnyObject>> = targets.iter().map(|&id| ns_u32(id)).collect();
        let refs: Vec<&AnyObject> = numbers.iter().map(|n| &**n).collect();
        let processes = ns_array(&refs);
        let alloc: Allocated<AnyObject> = msg_send![class, alloc];
        let description: Option<Retained<AnyObject>> =
            msg_send![alloc, initStereoMixdownOfProcesses: &*processes];
        let description = description.ok_or("could not create tap description")?;
        let _: () = msg_send![&*description, setName: &*ns_string("YTAmp Equalizer")];
        let _: () = msg_send![&*description, setPrivate: Bool::YES];
        let _: () = msg_send![&*description, setMuteBehavior: 2isize]; // CATapMutedWhenTapped
        let uuid: Retained<AnyObject> = msg_send![&*description, UUID];
        let tap_uid: Retained<AnyObject> = msg_send![&*uuid, UUIDString];

        let mut tap: AudioObjectID = 0;
        let status = AudioHardwareCreateProcessTap(Retained::as_ptr(&description) as *mut AnyObject, &mut tap);
        if status != 0 || tap == 0 {
            return Err(format!("AudioHardwareCreateProcessTap failed ({status})"));
        }

        // Clean up partial work on any later failure.
        struct Partial {
            tap: AudioObjectID,
            aggregate: AudioObjectID,
        }
        impl Drop for Partial {
            fn drop(&mut self) {
                unsafe {
                    if self.aggregate != 0 {
                        AudioHardwareDestroyAggregateDevice(self.aggregate);
                    }
                    if self.tap != 0 {
                        AudioHardwareDestroyProcessTap(self.tap);
                    }
                }
            }
        }
        let mut partial = Partial { tap, aggregate: 0 };

        // 2. Private aggregate device: default output + the tap.
        let output_uid = get_string(output, DEVICE_UID).ok_or("output device has no UID")?;
        let sub_device = ns_dict(&[("uid", &*output_uid)]);
        let tap_entry = ns_dict(&[("uid", &*tap_uid), ("drift", &*ns_bool(true))]);
        let aggregate_uid = format!("dev.ytamp.eq.{}.{}", std::process::id(), now_ms());
        let description = ns_dict(&[
            ("name", &*ns_string("YTAmp Equalizer")),
            ("uid", &*ns_string(&aggregate_uid)),
            ("master", &*output_uid),
            ("clock", &*output_uid),
            ("private", &*ns_bool(true)),
            ("stacked", &*ns_bool(false)),
            ("tapautostart", &*ns_bool(true)),
            ("subdevices", &*ns_array(&[&*sub_device])),
            ("taps", &*ns_array(&[&*tap_entry])),
        ]);
        let mut aggregate: AudioObjectID = 0;
        let status =
            AudioHardwareCreateAggregateDevice(Retained::as_ptr(&description) as *const c_void, &mut aggregate);
        if status != 0 || aggregate == 0 {
            return Err(format!("AudioHardwareCreateAggregateDevice failed ({status})"));
        }
        partial.aggregate = aggregate;

        // 3. The tap's stream comes after the output device's own input
        //    streams (for example a headset microphone), which we switch off
        //    so no microphone is ever opened.
        let device_inputs = get_ids(output, DEVICE_STREAMS, SCOPE_INPUT).len();
        let aggregate_inputs = get_ids(aggregate, DEVICE_STREAMS, SCOPE_INPUT).len();
        if aggregate_inputs <= device_inputs {
            return Err("the tap stream did not appear on the aggregate device".into());
        }
        let sample_rate = get_f64(aggregate, NOMINAL_SAMPLE_RATE, SCOPE_GLOBAL).unwrap_or(48_000.0);

        let context = Box::into_raw(Box::new(Context {
            params,
            vis,
            stats,
            tap_index: device_inputs,
            eq: UnsafeCell::new(Equalizer::new(sample_rate as f32)),
        }));
        let mut proc_id: *mut c_void = std::ptr::null_mut();
        let status = AudioDeviceCreateIOProcID(aggregate, io_proc, context as *mut c_void, &mut proc_id);
        if status != 0 || proc_id.is_null() {
            drop(Box::from_raw(context));
            return Err(format!("AudioDeviceCreateIOProcID failed ({status})"));
        }

        // Stream usage: only the tap stream is read.
        let mut usage: Vec<u8> = Vec::with_capacity(12 + 4 * aggregate_inputs);
        usage.extend_from_slice(&(proc_id as usize as u64).to_ne_bytes());
        usage.extend_from_slice(&(aggregate_inputs as u32).to_ne_bytes());
        for i in 0..aggregate_inputs {
            usage.extend_from_slice(&u32::from(i == device_inputs).to_ne_bytes());
        }
        let a = addr(IOPROC_STREAM_USAGE, SCOPE_INPUT);
        let status = AudioObjectSetPropertyData(
            aggregate,
            &a,
            0,
            std::ptr::null(),
            usage.len() as u32,
            usage.as_ptr() as *const c_void,
        );
        if status != 0 {
            eprintln!("[ytamp audio] could not restrict input streams ({status})");
        }

        let status = AudioDeviceStart(aggregate, proc_id);
        if status != 0 {
            AudioDeviceDestroyIOProcID(aggregate, proc_id);
            drop(Box::from_raw(context));
            return Err(format!("AudioDeviceStart failed ({status})"));
        }

        std::mem::forget(partial);
        Ok(Engine { targets, output, sample_rate, tap, aggregate, proc_id, context })
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            AudioDeviceStop(self.aggregate, self.proc_id);
            AudioDeviceDestroyIOProcID(self.aggregate, self.proc_id);
            AudioHardwareDestroyAggregateDevice(self.aggregate);
            AudioHardwareDestroyProcessTap(self.tap);
            drop(Box::from_raw(self.context));
        }
    }
}
