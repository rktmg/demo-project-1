// SPDX-License-Identifier: GPL-3.0-or-later
//! A CLAP plug-in with one knob, for the tests of the plug-in host.
#![allow(clippy::missing_safety_doc)]
use clap_sys::{entry::*, events::*, ext::params::*, factory::plugin_factory::*, host::*, plugin::*, process::*, version::*};
use std::ffi::{c_char, c_void, CStr};

struct Features([*const c_char; 2]);
unsafe impl Sync for Features {}
static FEATURES: Features = Features([c"audio-effect".as_ptr(), std::ptr::null()]);
struct Desc(clap_plugin_descriptor);
unsafe impl Sync for Desc {}
static DESC: Desc = Desc(clap_plugin_descriptor {
    clap_version: CLAP_VERSION,
    id: c"test.gain".as_ptr(),
    name: c"Test Gain".as_ptr(),
    vendor: c"YamAar".as_ptr(),
    url: c"".as_ptr(),
    manual_url: c"".as_ptr(),
    support_url: c"".as_ptr(),
    version: c"1".as_ptr(),
    description: c"".as_ptr(),
    features: FEATURES.0.as_ptr(),
});

unsafe fn gain<'a>(p: *const clap_plugin) -> &'a mut f64 {
    &mut *((*p).plugin_data as *mut f64)
}
unsafe extern "C" fn yes(_: *const clap_plugin) -> bool { true }
unsafe extern "C" fn nothing(_: *const clap_plugin) {}
unsafe extern "C" fn activate(_: *const clap_plugin, _: f64, _: u32, _: u32) -> bool { true }
unsafe extern "C" fn destroy(p: *const clap_plugin) {
    drop(Box::from_raw((*p).plugin_data as *mut f64));
    drop(Box::from_raw(p as *mut clap_plugin));
}
unsafe extern "C" fn process(p: *const clap_plugin, d: *const clap_process) -> clap_process_status {
    let d = &*d;
    let e = &*d.in_events;
    for i in 0..e.size.unwrap()(e) {
        let h = e.get.unwrap()(e, i);
        if (*h).type_ == CLAP_EVENT_PARAM_VALUE {
            *gain(p) = (*(h as *const clap_event_param_value)).value;
        }
    }
    let k = *gain(p) as f32;
    for c in 0..2 {
        let (i, o) = (*(*d.audio_inputs).data32.add(c), *(*d.audio_outputs).data32.add(c));
        (0..d.frames_count as usize).for_each(|n| *(o as *mut f32).add(n) = *i.add(n) * k);
    }
    CLAP_PROCESS_CONTINUE
}
unsafe extern "C" fn one(_: *const clap_plugin) -> u32 { 1 }
unsafe extern "C" fn info(_: *const clap_plugin, _: u32, o: *mut clap_param_info) -> bool {
    (*o).id = 7;
    (*o).flags = CLAP_PARAM_IS_AUTOMATABLE;
    for (i, b) in b"Gain".iter().enumerate() {
        (*o).name[i] = *b as c_char;
    }
    ((*o).min_value, (*o).max_value, (*o).default_value) = (0.0, 2.0, 1.0);
    true
}
static PARAMS: clap_plugin_params = clap_plugin_params { count: Some(one), get_info: Some(info), get_value: None, value_to_text: None, text_to_value: None, flush: None };
unsafe extern "C" fn extension(_: *const clap_plugin, id: *const c_char) -> *const c_void {
    if CStr::from_ptr(id) == CLAP_EXT_PARAMS { &PARAMS as *const _ as *const c_void } else { std::ptr::null() }
}
unsafe extern "C" fn create(_: *const clap_plugin_factory, _: *const clap_host, _: *const c_char) -> *const clap_plugin {
    Box::into_raw(Box::new(clap_plugin {
        desc: &DESC.0,
        plugin_data: Box::into_raw(Box::new(1.0f64)) as *mut c_void,
        init: Some(yes),
        destroy: Some(destroy),
        activate: Some(activate),
        deactivate: Some(nothing),
        start_processing: Some(yes),
        stop_processing: Some(nothing),
        reset: Some(nothing),
        process: Some(process),
        get_extension: Some(extension),
        on_main_thread: Some(nothing),
    }))
}
unsafe extern "C" fn plugins(_: *const clap_plugin_factory) -> u32 { 1 }
unsafe extern "C" fn describe(_: *const clap_plugin_factory, _: u32) -> *const clap_plugin_descriptor { &DESC.0 }
static FACTORY: clap_plugin_factory = clap_plugin_factory { get_plugin_count: Some(plugins), get_plugin_descriptor: Some(describe), create_plugin: Some(create) };
unsafe extern "C" fn init(_: *const c_char) -> bool { true }
unsafe extern "C" fn deinit() {}
unsafe extern "C" fn factory(_: *const c_char) -> *const c_void { &FACTORY as *const _ as *const c_void }

#[no_mangle]
pub static clap_entry: clap_plugin_entry = clap_plugin_entry { clap_version: CLAP_VERSION, init: Some(init), deinit: Some(deinit), get_factory: Some(factory) };
