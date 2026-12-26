// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Ffmpeg,
    Ffprobe,
}

fn find(name: &str, var: &str) -> PathBuf {
    if let Some(p) = std::env::var_os(var) {
        return p.into();
    }
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let mut dirs: Vec<PathBuf> = Vec::new();
    // Next to the program first: a package can bring its own copy.
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        dirs.push(d);
    }
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    // Programs started from the macOS Finder do not see the shell's PATH.
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from));
    dirs.into_iter().map(|d| d.join(&file)).find(|p| p.is_file()).unwrap_or_else(|| file.into())
}

pub fn command(tool: Tool) -> Command {
    static FFMPEG: OnceLock<PathBuf> = OnceLock::new();
    static FFPROBE: OnceLock<PathBuf> = OnceLock::new();
    let path = match tool {
        Tool::Ffmpeg => FFMPEG.get_or_init(|| find("ffmpeg", "YAMAARCUT_FFMPEG")),
        Tool::Ffprobe => FFPROBE.get_or_init(|| find("ffprobe", "YAMAARCUT_FFPROBE")),
    };
    let mut c = Command::new(path);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

pub fn ffmpeg_version() -> Option<String> {
    let probe = command(Tool::Ffprobe).arg("-version").output().ok()?;
    let out = command(Tool::Ffmpeg).arg("-version").output().ok()?;
    let ok = probe.status.success() && out.status.success();
    ok.then(|| String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").to_string())
}

/// Names of the encoders this ffmpeg has.
pub fn encoders() -> &'static HashSet<String> {
    static LIST: OnceLock<HashSet<String>> = OnceLock::new();
    LIST.get_or_init(|| {
        let out = command(Tool::Ffmpeg).args(["-hide_banner", "-encoders"]).output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        text.lines().filter_map(|l| l.split_whitespace().nth(1)).map(String::from).collect()
    })
}

/// Choices that hold for every viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoding {
    /// Let the graphics card decode large pictures.
    pub hardware: bool,
    /// Use the small copies where there are any. Exports never do.
    pub proxies: bool,
}

static HARDWARE: AtomicBool = AtomicBool::new(false);
static PROXIES: AtomicBool = AtomicBool::new(true);

pub fn set_decoding(d: Decoding) {
    HARDWARE.store(d.hardware, Ordering::Relaxed);
    PROXIES.store(d.proxies, Ordering::Relaxed);
}

pub(crate) fn decoding() -> Decoding {
    Decoding { hardware: HARDWARE.load(Ordering::Relaxed), proxies: PROXIES.load(Ordering::Relaxed) }
}

pub fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("YAMAARCUT_CACHE") {
        return d.into();
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| home().map(|h| h.join(".cache")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("yamaarcut")
}

/// The end of a program's error output, for messages.
pub fn last_lines(stderr: &[u8], n: usize) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}
