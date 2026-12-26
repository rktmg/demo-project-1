// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound effects from CLAP plug-ins. A plug-in runs inside this process; its settings are its
//! parameters, shown by the editor's own window. Its own window is not opened.

use crate::dsp::Fx;
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::latency::{clap_plugin_latency, CLAP_EXT_LATENCY};
use clap_sys::ext::params::*;
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::*;
use clap_sys::version::{clap_version_is_compatible, CLAP_VERSION};
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use yc_core::PluginRef;

/// A plug-in that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub id: String,
    pub name: String,
    pub vendor: String,
}

/// One of its parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub id: u32,
    pub name: String,
    pub module: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub stepped: bool,
}

/// A loaded file. It stays loaded: many plug-ins do not survive being taken out again.
struct File {
    _library: libloading::Library,
    factory: *const clap_plugin_factory,
}
// The factory's functions may be called from any thread that calls them one at a time; `FILES`
// sees to that.
unsafe impl Send for File {}
unsafe impl Sync for File {}

fn files() -> &'static Mutex<HashMap<PathBuf, Option<Arc<File>>>> {
    static FILES: OnceLock<Mutex<HashMap<PathBuf, Option<Arc<File>>>>> = OnceLock::new();
    FILES.get_or_init(Default::default)
}

/// On a Mac a plug-in is a folder with the program inside.
fn program(path: &Path) -> PathBuf {
    if path.is_dir() {
        let inside = path.join("Contents/MacOS");
        if let Some(f) = std::fs::read_dir(inside).into_iter().flatten().flatten().next() {
            return f.path();
        }
    }
    path.to_path_buf()
}

fn load(path: &Path) -> Option<Arc<File>> {
    files()
        .lock()
        .entry(path.to_path_buf())
        .or_insert_with(|| unsafe {
            // SAFETY: running the file's code is what loading a plug-in means; the user chose
            // the folders. Everything after follows the CLAP rules for the entry.
            let library = libloading::Library::new(program(path)).ok()?;
            let entry = *library.get::<*const clap_plugin_entry>(b"clap_entry\0").ok()?;
            let e = entry.as_ref()?;
            if !clap_version_is_compatible(e.clap_version) {
                return None;
            }
            let name = CString::new(path.to_string_lossy().as_bytes()).ok()?;
            if !(e.init?)(name.as_ptr()) {
                return None;
            }
            let factory = (e.get_factory?)(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory;
            (!factory.is_null()).then(|| Arc::new(File { _library: library, factory }))
        })
        .clone()
}

unsafe fn text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
}

/// The folders plug-ins are usually in.
pub fn folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut v: Vec<PathBuf> = std::env::var_os("CLAP_PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if cfg!(target_os = "macos") {
        v.extend([home.join("Library/Audio/Plug-Ins/CLAP"), "/Library/Audio/Plug-Ins/CLAP".into()]);
    } else if cfg!(windows) {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
        v.extend(var("COMMONPROGRAMFILES").map(|p| p.join("CLAP")));
        v.extend(var("LOCALAPPDATA").map(|p| p.join("Programs/Common/CLAP")));
    } else {
        v.extend([home.join(".clap"), "/usr/lib/clap".into(), "/usr/local/lib/clap".into()]);
    }
    v
}

/// Looks through folders, and folders in them.
pub fn scan(folders: &[PathBuf]) -> Vec<Found> {
    fn look(dir: &Path, deep: usize, out: &mut Vec<PathBuf>) {
        for p in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.extension().is_some_and(|e| e == "clap") {
                out.push(p);
            } else if p.is_dir() && deep < 4 {
                look(&p, deep + 1, out);
            }
        }
    }
    let mut paths = Vec::new();
    folders.iter().for_each(|f| look(f, 0, &mut paths));
    let mut out = Vec::new();
    for path in paths {
        let Some(f) = load(&path) else { continue };
        unsafe {
            // SAFETY: the factory is valid as long as the file is loaded, which is for ever.
            let factory = &*f.factory;
            let (Some(count), Some(get)) = (factory.get_plugin_count, factory.get_plugin_descriptor) else { continue };
            for i in 0..count(f.factory) {
                let Some(d) = get(f.factory, i).as_ref() else { continue };
                // Only what changes sound; instruments have nothing to play here.
                let mut effect = false;
                let mut p = d.features;
                while !p.is_null() && !(*p).is_null() {
                    effect |= text(*p) == "audio-effect";
                    p = p.add(1);
                }
                if effect {
                    out.push(Found { path: path.clone(), id: text(d.id), name: text(d.name), vendor: text(d.vendor) });
                }
            }
        }
    }
    out.sort_by_key(|f| f.name.to_lowercase());
    out.dedup_by(|a, b| a.id == b.id);
    out
}

unsafe extern "C" fn no_extension(_: *const clap_host, _: *const c_char) -> *const c_void {
    std::ptr::null()
}
unsafe extern "C" fn nothing(_: *const clap_host) {}

/// A plug-in that was made and is ready for sound.
struct Made {
    plugin: *const clap_plugin,
    // The plug-in keeps a pointer to this.
    _host: Box<clap_host>,
    _file: Arc<File>,
    latency: usize,
    running: bool,
}
// SAFETY: a mixer and all it holds is used by one thread at a time.
unsafe impl Send for Made {}

const MOST: usize = 4096;

impl Made {
    fn new(r: &PluginRef) -> Option<Self> {
        let file = load(&r.path)?;
        let host = Box::new(clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::null_mut(),
            name: c"YamAarCut".as_ptr(),
            vendor: c"YamAar".as_ptr(),
            url: c"".as_ptr(),
            version: c"1".as_ptr(),
            get_extension: Some(no_extension),
            request_restart: Some(nothing),
            request_process: Some(nothing),
            request_callback: Some(nothing),
        });
        let id = CString::new(r.id.as_str()).ok()?;
        // One plug-in is made at a time.
        static MAKING: Mutex<()> = Mutex::new(());
        let _one = MAKING.lock();
        unsafe {
            // SAFETY: the calls come in the order CLAP asks for: create, init, activate, start.
            let plugin = ((*file.factory).create_plugin?)(file.factory, &*host, id.as_ptr());
            let p = plugin.as_ref()?;
            if !p.init.is_some_and(|f| f(plugin)) {
                if let Some(f) = p.destroy {
                    f(plugin);
                }
                return None;
            }
            let mut me = Self { plugin, _host: host, _file: file, latency: 0, running: false };
            if !p.activate.is_some_and(|f| f(plugin, 48_000.0, 1, MOST as u32)) {
                return None;
            }
            me.running = true;
            if let Some(l) = me.extension::<clap_plugin_latency>(CLAP_EXT_LATENCY).and_then(|l| l.get) {
                me.latency = l(plugin) as usize;
            }
            Some(me)
        }
    }

    fn extension<T>(&self, id: &CStr) -> Option<&T> {
        // SAFETY: `id` names an extension whose table is a `T`; it lives as long as the plug-in.
        unsafe { ((*self.plugin).get_extension?)(self.plugin, id.as_ptr()).cast::<T>().as_ref() }
    }

    fn params(&self) -> Vec<Param> {
        let Some(e) = self.extension::<clap_plugin_params>(CLAP_EXT_PARAMS) else { return Vec::new() };
        let (Some(count), Some(info)) = (e.count, e.get_info) else { return Vec::new() };
        unsafe {
            // SAFETY: the plug-in fills in a table that is large enough.
            (0..count(self.plugin))
                .filter_map(|i| {
                    let mut p: clap_param_info = std::mem::zeroed();
                    info(self.plugin, i, &mut p).then(|| p)
                })
                .filter(|p| p.flags & (CLAP_PARAM_IS_HIDDEN | CLAP_PARAM_IS_READONLY) == 0)
                .map(|p| Param {
                    id: p.id,
                    name: text(p.name.as_ptr()),
                    module: text(p.module.as_ptr()),
                    min: p.min_value,
                    max: p.max_value,
                    default: p.default_value,
                    stepped: p.flags & CLAP_PARAM_IS_STEPPED != 0,
                })
                .collect()
        }
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        unsafe {
            // SAFETY: nothing else holds the plug-in any more.
            let p = &*self.plugin;
            if self.running {
                if let Some(f) = p.stop_processing {
                    f(self.plugin);
                }
                if let Some(f) = p.deactivate {
                    f(self.plugin);
                }
            }
            if let Some(f) = p.destroy {
                f(self.plugin);
            }
        }
    }
}

/// The parameters of a plug-in, for its window. `None` when it cannot be loaded.
pub fn params(r: &PluginRef) -> Option<Vec<Param>> {
    Made::new(r).map(|m| m.params())
}

/// Delays plug-ins told when they were made, by file and name.
static LATE: Mutex<BTreeMap<(PathBuf, String), usize>> = Mutex::new(BTreeMap::new());

pub fn latency(r: &PluginRef) -> usize {
    LATE.lock().get(&(r.path.clone(), r.id.clone())).copied().unwrap_or(0)
}

/// A plug-in as an effect in a chain. One that cannot be loaded lets the sound through.
pub struct Plugin {
    made: Option<Made>,
    /// What the plug-in was told last.
    told: BTreeMap<u32, f64>,
    want: BTreeMap<u32, f64>,
    clock: i64,
    started: bool,
}

impl Plugin {
    pub fn new(r: &PluginRef) -> Self {
        let made = Made::new(r);
        if let Some(m) = &made {
            LATE.lock().insert((r.path.clone(), r.id.clone()), m.latency);
        }
        Self { made, told: BTreeMap::new(), want: r.values.clone(), clock: 0, started: false }
    }
}

unsafe extern "C" fn count(l: *const clap_input_events) -> u32 {
    (*((*l).ctx as *const Vec<clap_event_param_value>)).len() as u32
}
unsafe extern "C" fn event(l: *const clap_input_events, i: u32) -> *const clap_event_header {
    let v = &*((*l).ctx as *const Vec<clap_event_param_value>);
    v.get(i as usize).map_or(std::ptr::null(), |e| &e.header)
}
unsafe extern "C" fn swallow(_: *const clap_output_events, _: *const clap_event_header) -> bool {
    true
}

impl Fx for Plugin {
    fn set(&mut self, values: &BTreeMap<u32, f64>) {
        if self.want != *values {
            self.want = values.clone();
        }
    }

    fn latency(&self) -> usize {
        self.made.as_ref().map_or(0, |m| m.latency)
    }

    fn run(&mut self, buf: &mut [f32], _: &[f32], _: Option<&[f32]>) {
        let Some(m) = &self.made else { return };
        for part in buf.chunks_mut(MOST * 2) {
            let n = part.len() / 2;
            let mut inp = [vec![0.0f32; n], vec![0.0f32; n]];
            let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
            for (i, s) in part.chunks_exact(2).enumerate() {
                (inp[0][i], inp[1][i]) = (s[0], s[1]);
            }
            let told = &self.told;
            let events: Vec<clap_event_param_value> = self
                .want
                .iter()
                .filter(|(k, v)| told.get(k) != Some(v))
                .map(|(k, v)| clap_event_param_value {
                    header: clap_event_header {
                        size: std::mem::size_of::<clap_event_param_value>() as u32,
                        time: 0,
                        space_id: CLAP_CORE_EVENT_SPACE_ID,
                        type_: CLAP_EVENT_PARAM_VALUE,
                        flags: 0,
                    },
                    param_id: *k as clap_id,
                    cookie: std::ptr::null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    value: *v,
                })
                .collect();
            self.told = self.want.clone();
            let mut pi = inp.each_mut().map(|v| v.as_mut_ptr());
            let mut po = out.each_mut().map(|v| v.as_mut_ptr());
            let port = |p: &mut [*mut f32; 2]| clap_audio_buffer {
                data32: p.as_mut_ptr() as *mut *mut f32,
                data64: std::ptr::null_mut(),
                channel_count: 2,
                latency: 0,
                constant_mask: 0,
            };
            let (a, mut b) = (port(&mut pi), port(&mut po));
            let list = clap_input_events { ctx: &events as *const _ as *mut c_void, size: Some(count), get: Some(event) };
            let sink = clap_output_events { ctx: std::ptr::null_mut(), try_push: Some(swallow) };
            let p = clap_process {
                steady_time: self.clock,
                frames_count: n as u32,
                transport: std::ptr::null(),
                audio_inputs: &a,
                audio_outputs: &mut b,
                audio_inputs_count: 1,
                audio_outputs_count: 1,
                in_events: &list,
                out_events: &sink,
            };
            // SAFETY: every pointer in `p` lives until the call returns, and the plug-in was
            // activated for blocks of this size.
            let status = unsafe {
                let q = &*m.plugin;
                if !self.started {
                    self.started = q.start_processing.is_none_or(|f| f(m.plugin));
                }
                match q.process.filter(|_| self.started) {
                    Some(f) => f(m.plugin, &p),
                    None => CLAP_PROCESS_ERROR,
                }
            };
            self.clock += n as i64;
            if status != CLAP_PROCESS_ERROR {
                for (i, s) in part.chunks_exact_mut(2).enumerate() {
                    for c in 0..2 {
                        let v = out[c][i];
                        s[c] = if v.is_finite() { v } else { 0.0 };
                    }
                }
            }
        }
    }
}
