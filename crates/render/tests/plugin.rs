// SPDX-License-Identifier: GPL-3.0-or-later
//! The plug-in host with a real plug-in, `examples/gain.rs`.
use yc_core::{AudioFx, PluginRef};
use yc_render::{clap, dsp};

#[test]
fn a_plug_in_is_found_shown_and_heard() {
    let ok = std::process::Command::new(env!("CARGO")).args(["build", "-q", "-p", "yc-render", "--example", "gain"]).status().unwrap();
    assert!(ok.success());
    let exe = std::env::current_exe().unwrap();
    let names = ["libgain.so", "libgain.dylib", "gain.dll"];
    let built = exe.ancestors().flat_map(|d| names.iter().map(move |n| d.join("examples").join(n))).find(|p| p.exists());
    let built = built.expect("the example is built with the tests");
    let dir = std::env::temp_dir().join(format!("yc-clap-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("inside")).unwrap();
    std::fs::copy(built, dir.join("inside/gain.clap")).unwrap();
    std::fs::write(dir.join("broken.clap"), "not a program").unwrap();
    let found = clap::scan(&[dir.clone()]);
    assert_eq!(found.len(), 1);
    let mut r = PluginRef { path: found[0].path.clone(), id: found[0].id.clone(), name: found[0].name.clone(), values: Default::default(), state: String::new() };
    let p = clap::params(&r).unwrap();
    assert_eq!((p[0].id, p[0].name.as_str(), p[0].max), (7, "Gain", 2.0));
    r.values.insert(7, 0.5);
    let f = AudioFx::plugin(r.clone());
    let mut fx = dsp::make_for(&f);
    let mut buf = vec![0.8f32; 20_000];
    fx.run(&mut buf, &[], None);
    assert!(buf.iter().all(|v| (v - 0.4).abs() < 1e-6));
    fx.set(&[(7, 1.5)].into());
    buf.fill(0.2);
    fx.run(&mut buf, &[], None);
    assert!(buf.iter().all(|v| (v - 0.3).abs() < 1e-6));
    // One that is gone lets the sound through.
    let gone = AudioFx::plugin(PluginRef { path: "/nowhere.clap".into(), ..r });
    dsp::make_for(&gone).run(&mut buf, &[], None);
    assert!((buf[0] - 0.3).abs() < 1e-6);
    // Windows keeps a loaded plug-in's file: what cannot be removed stays in the temporary folder.
    let _ = std::fs::remove_dir_all(dir);
}
