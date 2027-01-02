//! As much of a CLAP host as it takes to load the plugins through their entry point.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_MIDI, CLAP_EVENT_NOTE_OFF, CLAP_EVENT_NOTE_ON, CLAP_EVENT_TRANSPORT,
    CLAP_TRANSPORT_HAS_BEATS_TIMELINE, CLAP_TRANSPORT_HAS_SECONDS_TIMELINE, CLAP_TRANSPORT_HAS_TEMPO,
    CLAP_TRANSPORT_HAS_TIME_SIGNATURE, CLAP_TRANSPORT_IS_PLAYING, clap_event_header, clap_event_midi, clap_event_note,
    clap_event_transport, clap_input_events, clap_output_events,
};
use clap_sys::ext::gui::{CLAP_EXT_GUI, clap_host_gui};
use clap_sys::ext::latency::{CLAP_EXT_LATENCY, clap_host_latency, clap_plugin_latency};
use clap_sys::ext::state::{CLAP_EXT_STATE, clap_plugin_state};
use clap_sys::factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory};
use clap_sys::fixedpoint::{CLAP_BEATTIME_FACTOR, CLAP_SECTIME_FACTOR};
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::{CLAP_PROCESS_ERROR, clap_process};
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;

unsafe extern "C" {
    static clap_entry: clap_plugin_entry;
}

/// Whether the plugin waits for a call on the main thread, and the size its editor asked for:
/// the width in the upper half. There is one host for all instances, which is enough here.
pub static CALLBACK: AtomicBool = AtomicBool::new(false);
pub static RESIZE: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn extension(_: *const clap_host, id: *const c_char) -> *const c_void {
    // SAFETY: the plugin passes a C string.
    let id = unsafe { CStr::from_ptr(id) };
    if id == CLAP_EXT_GUI {
        (&raw const HOST_GUI).cast()
    } else if id == CLAP_EXT_LATENCY {
        (&raw const HOST_LATENCY).cast()
    } else {
        null()
    }
}

unsafe extern "C" fn nothing(_: *const clap_host) {}

unsafe extern "C" fn callback(_: *const clap_host) {
    CALLBACK.store(true, Ordering::Release);
}

unsafe extern "C" fn resize(_: *const clap_host, w: u32, h: u32) -> bool {
    RESIZE.store(u64::from(w) << 32 | u64::from(h), Ordering::Release);
    true
}

unsafe extern "C" fn refuse(_: *const clap_host) -> bool {
    false
}

unsafe extern "C" fn closed(_: *const clap_host, _: bool) {}

static HOST_GUI: clap_host_gui = clap_host_gui {
    resize_hints_changed: Some(nothing),
    request_resize: Some(resize),
    request_show: Some(refuse),
    request_hide: Some(refuse),
    closed: Some(closed),
};

static HOST_LATENCY: clap_host_latency = clap_host_latency { changed: Some(nothing) };

static HOST: clap_host = clap_host {
    clap_version: CLAP_VERSION,
    host_data: null_mut(),
    name: c"xmod test host".as_ptr(),
    vendor: c"".as_ptr(),
    url: c"".as_ptr(),
    version: c"1".as_ptr(),
    get_extension: Some(extension),
    request_restart: Some(nothing),
    request_process: Some(nothing),
    request_callback: Some(callback),
};

fn factory() -> &'static clap_plugin_factory {
    // SAFETY: the entry is this crate's own static, and a factory lives as long as the entry.
    unsafe {
        assert!(clap_entry.init.expect("init")(c"".as_ptr()));
        clap_entry.get_factory.expect("get_factory")(CLAP_PLUGIN_FACTORY_ID.as_ptr())
            .cast::<clap_plugin_factory>()
            .as_ref()
            .expect("a plugin factory")
    }
}

fn header(size: usize, kind: u16) -> clap_event_header {
    clap_event_header { size: size as u32, time: 0, space_id: CLAP_CORE_EVENT_SPACE_ID, type_: kind, flags: 0 }
}

/// The ids of all plugins in the binary.
#[allow(dead_code, reason = "each user takes a part of this module")]
pub fn ids() -> Vec<&'static CStr> {
    let f = factory();
    // SAFETY: descriptors and their strings are static.
    unsafe {
        (0..f.get_plugin_count.expect("get_plugin_count")(f))
            .map(|i| CStr::from_ptr((*f.get_plugin_descriptor.expect("descriptor")(f, i)).id))
            .collect()
    }
}

/// Keep the tests out of the studio of the computer they run on: every instance is alone.
#[allow(dead_code, reason = "each user takes a part of this module")]
pub fn alone() {
    xmod::seat::use_studio(zerosize_xmod::Studio::loopback);
}

pub struct Instance(pub *const clap_plugin);

#[allow(dead_code, reason = "each user takes a part of this module")]
impl Instance {
    /// An active instance at `sr` that accepts up to 512 frames.
    pub fn new(id: &CStr, sr: f64) -> Self {
        let f = factory();
        // SAFETY: called in the order CLAP asks for, with a host that is static.
        unsafe {
            let p = f.create_plugin.expect("create_plugin")(f, &raw const HOST, id.as_ptr());
            assert!(!p.is_null(), "no plugin {id:?}");
            assert!((*p).init.expect("init")(p));
            assert!((*p).activate.expect("activate")(p, sr, 1, 512));
            assert!((*p).start_processing.expect("start_processing")(p));
            Self(p)
        }
    }

    pub fn extension<T>(&self, id: &CStr) -> Option<&T> {
        // SAFETY: `T` is the type that CLAP gives to `id`, and lives as long as the plugin.
        unsafe { (*self.0).get_extension.expect("get_extension")(self.0, id.as_ptr()).cast::<T>().as_ref() }
    }

    /// What a host does on its main thread between two events.
    pub fn idle(&self) {
        if CALLBACK.swap(false, Ordering::AcqRel) {
            // SAFETY: called on the thread that made the plugin.
            unsafe { (*self.0).on_main_thread.expect("on_main_thread")(self.0) };
        }
    }

    /// Processes one block, with a note at its start if there is one. The song is at `beat` at 120 beats per minute, or
    /// stands.
    pub fn process(&self, frames: usize, beat: Option<f64>, note: Option<i16>) -> [Vec<f32>; 2] {
        self.exchange(frames, beat, note, None, &mut Vec::new())
    }

    /// The same with three bytes of MIDI at the start. What comes back besides sound goes into `sent`: whether a note
    /// starts, its channel and its key. The sidechain hears a loud hum.
    pub fn exchange(
        &self,
        frames: usize,
        beat: Option<f64>,
        note: Option<i16>,
        midi: Option<[u8; 3]>,
        sent: &mut Vec<(bool, i16, i16)>,
    ) -> [Vec<f32>; 2] {
        unsafe extern "C" fn size(list: *const clap_input_events) -> u32 {
            // SAFETY: `ctx` is the vector below.
            unsafe { (*(*list).ctx.cast::<Vec<*const clap_event_header>>()).len() as u32 }
        }
        unsafe extern "C" fn get(list: *const clap_input_events, i: u32) -> *const clap_event_header {
            // SAFETY: `ctx` is the vector below.
            unsafe { (&(*(*list).ctx.cast::<Vec<*const clap_event_header>>()))[i as usize] }
        }
        unsafe extern "C" fn push(list: *const clap_output_events, event: *const clap_event_header) -> bool {
            // SAFETY: `ctx` is `sent`, and the type says what the event is.
            unsafe {
                let starts = (*event).type_ == CLAP_EVENT_NOTE_ON;
                if starts || (*event).type_ == CLAP_EVENT_NOTE_OFF {
                    let note = event.cast::<clap_event_note>().read_unaligned();
                    (*(*list).ctx.cast::<Vec<(bool, i16, i16)>>()).push((starts, note.channel, note.key));
                }
            }
            true
        }
        let note = note.map(|key| clap_event_note {
            header: header(size_of::<clap_event_note>(), CLAP_EVENT_NOTE_ON),
            note_id: -1,
            port_index: 0,
            channel: 0,
            key,
            velocity: 0.8,
        });
        let midi = midi.map(|data| clap_event_midi {
            header: header(size_of::<clap_event_midi>(), CLAP_EVENT_MIDI),
            port_index: 0,
            data,
        });
        let note = note.as_ref().map(|e| std::ptr::from_ref(e).cast::<clap_event_header>());
        let midi = midi.as_ref().map(|e| std::ptr::from_ref(e).cast::<clap_event_header>());
        let mut events: Vec<_> = note.into_iter().chain(midi).collect();
        let input = clap_input_events { ctx: (&raw mut events).cast(), size: Some(size), get: Some(get) };
        // The plugin calls `push` while it must not allocate.
        sent.reserve(1024);
        let output = clap_output_events { ctx: std::ptr::from_mut(sent).cast(), try_push: Some(push) };
        let at = beat.unwrap_or(0.0);
        let playing = if beat.is_some() { CLAP_TRANSPORT_IS_PLAYING } else { 0 };
        let transport = clap_event_transport {
            header: header(size_of::<clap_event_transport>(), CLAP_EVENT_TRANSPORT),
            flags: playing
                | CLAP_TRANSPORT_HAS_TEMPO
                | CLAP_TRANSPORT_HAS_BEATS_TIMELINE
                | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE
                | CLAP_TRANSPORT_HAS_TIME_SIGNATURE,
            song_pos_beats: (at * CLAP_BEATTIME_FACTOR as f64).round() as i64,
            song_pos_seconds: (at / 2.0 * CLAP_SECTIME_FACTOR as f64).round() as i64,
            tempo: 120.0,
            tempo_inc: 0.0,
            loop_start_beats: 0,
            loop_end_beats: 0,
            loop_start_seconds: 0,
            loop_end_seconds: 0,
            bar_start: 0,
            bar_number: 0,
            tsig_num: 4,
            tsig_denom: 4,
        };
        let mut hum: Vec<f32> = (0..frames).map(|i| 0.5 * (i as f32 * 0.03).sin()).collect();
        let mut hums = [hum.as_mut_ptr(); 2];
        let ins = [clap_audio_buffer {
            data32: hums.as_mut_ptr(),
            data64: null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        }];
        let mut out = [vec![0.0_f32; frames], vec![0.0_f32; frames]];
        let mut channels = out.each_mut().map(Vec::as_mut_ptr);
        let mut outs = [clap_audio_buffer {
            data32: channels.as_mut_ptr(),
            data64: null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        }];
        let process = clap_process {
            steady_time: -1,
            frames_count: frames as u32,
            transport: &raw const transport,
            audio_inputs: ins.as_ptr(),
            audio_outputs: outs.as_mut_ptr(),
            audio_inputs_count: 1,
            audio_outputs_count: 1,
            in_events: &raw const input,
            out_events: &raw const output,
        };
        // SAFETY: every pointer above is valid until the call returns.
        let status = unsafe { (*self.0).process.expect("process")(self.0, &raw const process) };
        assert_ne!(status, CLAP_PROCESS_ERROR);
        out
    }

    /// The latency that the plugin reports, in frames.
    pub fn latency(&self) -> u32 {
        let latency: &clap_plugin_latency = self.extension(CLAP_EXT_LATENCY).expect("latency");
        // SAFETY: the extension belongs to the living plugin.
        unsafe { latency.get.expect("get")(self.0) }
    }

    pub fn save(&self) -> Vec<u8> {
        unsafe extern "C" fn write(s: *const clap_ostream, data: *const c_void, n: u64) -> i64 {
            // SAFETY: `ctx` is the vector below, and `data` holds `n` bytes.
            unsafe {
                let to = &mut *(*s).ctx.cast::<Vec<u8>>();
                to.extend_from_slice(std::slice::from_raw_parts(data.cast(), n as usize));
            }
            n as i64
        }
        let mut to = Vec::<u8>::new();
        let stream = clap_ostream { ctx: (&raw mut to).cast(), write: Some(write) };
        let state: &clap_plugin_state = self.extension(CLAP_EXT_STATE).expect("state");
        // SAFETY: the stream outlives the call.
        assert!(unsafe { state.save.expect("save")(self.0, &raw const stream) });
        to
    }

    pub fn load(&self, bytes: &[u8]) {
        unsafe extern "C" fn read(s: *const clap_istream, data: *mut c_void, n: u64) -> i64 {
            // SAFETY: `ctx` is the slice below, and `data` has room for `n` bytes.
            unsafe {
                let from = &mut *(*s).ctx.cast::<&[u8]>();
                let n = from.len().min(n as usize);
                std::ptr::copy_nonoverlapping(from.as_ptr(), data.cast(), n);
                *from = &from[n..];
                n as i64
            }
        }
        let mut from = bytes;
        let stream = clap_istream { ctx: (&raw mut from).cast(), read: Some(read) };
        let state: &clap_plugin_state = self.extension(CLAP_EXT_STATE).expect("state");
        // SAFETY: the stream outlives the call.
        assert!(unsafe { state.load.expect("load")(self.0, &raw const stream) });
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the reverse of `new`; nothing uses the plugin afterwards.
        unsafe {
            (*self.0).stop_processing.expect("stop_processing")(self.0);
            (*self.0).deactivate.expect("deactivate")(self.0);
            (*self.0).destroy.expect("destroy")(self.0);
        }
    }
}
