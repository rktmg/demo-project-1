// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning speech into captions with whisper.cpp, which runs on this computer as a separate
//! program, as FFmpeg does. Nothing is sent anywhere.

use crate::tools::{command, last_lines, Tool};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use yc_core::subtitles::{parse, Cue};

/// Names whisper.cpp's program has or had.
const NAMES: [&str; 3] = ["whisper-cli", "whisper-cpp", "whisper.cpp"];

/// The program, if it is beside ours, on the search path or where Homebrew puts it.
pub fn find_speech_program() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).into_iter().collect();
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.iter().flat_map(|d| NAMES.map(|n| d.join(format!("{n}{}", std::env::consts::EXE_SUFFIX)))).find(|p| p.is_file())
}

/// The sound for the program: 16 kHz, one channel. Takes 48 kHz stereo piece by piece.
pub struct SpeechFile {
    child: Child,
    input: Option<ChildStdin>,
}

impl SpeechFile {
    pub fn create(path: &Path) -> Result<Self, String> {
        let mut child = command(Tool::Ffmpeg)
            .args(["-v", "error", "-y", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i", "pipe:0", "-ar", "16000", "-ac", "1", "-c:a", "pcm_s16le"])
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot run ffmpeg: {e}"))?;
        let input = child.stdin.take();
        Ok(Self { child, input })
    }

    pub fn write(&mut self, stereo: &[f32]) -> Result<(), String> {
        let bytes: Vec<u8> = stereo.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.input.as_mut().ok_or("The file is closed")?.write_all(&bytes).map_err(|e| e.to_string())
    }

    pub fn finish(mut self) -> Result<(), String> {
        drop(self.input.take());
        let mut log = Vec::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_end(&mut log);
        }
        let ok = self.child.wait().map_err(|e| e.to_string())?.success();
        if ok { Ok(()) } else { Err(last_lines(&log, 2)) }
    }
}

impl Drop for SpeechFile {
    fn drop(&mut self) {
        // Left half-way: nothing may go on running.
        if self.input.take().is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Speech {
    pub program: PathBuf,
    /// A ggml model file, such as `ggml-base.bin`.
    pub model: PathBuf,
    /// Two letters, or `auto`.
    pub language: String,
    /// Into English.
    pub translate: bool,
    /// Letters in a caption, at most; 0 = whole sentences.
    pub letters: u32,
}

/// Writes down what is said in a sound file. Times count from its beginning.
pub fn transcribe(wav: &Path, s: &Speech, cancel: &AtomicBool, mut progress: impl FnMut(f32)) -> Result<Vec<Cue>, String> {
    let out = wav.with_extension("");
    let mut c = Command::new(&s.program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c.arg("-m").arg(&s.model).arg("-f").arg(wav).args(["-l", &s.language, "-osrt", "-pp", "-of"]).arg(&out);
    if s.letters > 0 {
        c.args(["-ml", &s.letters.to_string(), "-sow"]);
    }
    if s.translate {
        c.arg("-tr");
    }
    let mut child = c
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", s.program.display()))?;
    let log = child.stderr.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(log).split(b'\n').map_while(Result::ok) {
            if tx.send(String::from_utf8_lossy(&l).into_owned()).is_err() {
                break;
            }
        }
    });
    let mut said = Vec::new();
    let mut hear = |l: String| match l.split("progress =").nth(1).and_then(|p| p.trim().trim_end_matches('%').trim().parse::<f32>().ok()) {
        Some(p) => progress(p / 100.0),
        None => said.push(l),
    };
    let status = loop {
        rx.try_iter().for_each(&mut hear);
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    // A quick program is done before its last words were read.
    rx.iter().for_each(&mut hear);
    let srt = out.with_extension("srt");
    let text = std::fs::read_to_string(&srt);
    let _ = std::fs::remove_file(&srt);
    match text {
        Ok(t) if status.success() => Ok(parse(&t)),
        _ => {
            let why = last_lines(said.join("\n").as_bytes(), 2);
            Err(if why.is_empty() { "The speech program made no captions".into() } else { why })
        }
    }
}

/// Takes out what whisper writes for sounds that are not speech: `[Music]`, `(applause)`.
pub fn only_speech(cues: Vec<Cue>) -> Vec<Cue> {
    let noise = |t: &str| {
        let t = t.trim();
        let wrapped = |a: char, b: char| t.starts_with(a) && t.ends_with(b);
        t.is_empty() || wrapped('[', ']') || wrapped('(', ')') || wrapped('*', '*') || t.chars().all(|c| !c.is_alphanumeric())
    };
    cues.into_iter().filter(|c| !noise(&c.text)).collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn program(dir: &Path, text: &str) -> PathBuf {
        let p = dir.join("whisper-cli");
        std::fs::write(&p, text).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn captions_come_from_the_program() {
        let dir = std::env::temp_dir().join(format!("yc-speech-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("sound.wav");
        let mut f = SpeechFile::create(&wav).unwrap();
        f.write(&vec![0.1; 48_000 * 2]).unwrap();
        f.finish().unwrap();
        let m = crate::probe(&wav).unwrap();
        assert!((m.duration_us - 1_000_000).abs() < 1000 && m.channels == 1);
        // A stand-in that checks what it is given and answers as whisper.cpp does.
        let fake = "#!/bin/sh\n[ -f \"$4\" ] || exit 3\nwhile [ $# -gt 0 ]; do [ \"$1\" = -of ] && o=$2; shift; done\n\
            echo 'whisper_print_progress_callback: progress =  40%' >&2\n\
            printf '1\\n00:00:00,000 --> 00:00:00,500\\n Hello there.\\n\\n2\\n00:00:00,500 --> 00:00:00,900\\n [Music]\\n\\n' > \"$o.srt\"\n";
        let mut s = Speech { program: program(&dir, fake), model: dir.join("m.bin"), language: "auto".into(), translate: false, letters: 42 };
        // Again and again, because a program may end before its words were read.
        let mut cues = Vec::new();
        for _ in 0..20 {
            let mut seen = 0.0;
            cues = transcribe(&wav, &s, &AtomicBool::new(false), |p| seen = p).unwrap();
            assert_eq!((cues.len(), seen), (2, 0.4));
        }
        let cues = only_speech(cues);
        assert_eq!(cues, [Cue { start_us: 0, end_us: 500_000, text: "Hello there.".into() }]);
        // What goes wrong is told.
        s.program = program(&dir, "#!/bin/sh\necho 'error: failed to open model' >&2\nexit 1\n");
        assert_eq!(transcribe(&wav, &s, &AtomicBool::new(false), |_| ()).unwrap_err(), "error: failed to open model");
        s.program = program(&dir, "#!/bin/sh\nexec sleep 20\n");
        assert_eq!(transcribe(&wav, &s, &AtomicBool::new(true), |_| ()).unwrap_err(), "Cancelled");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
