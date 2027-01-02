// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies of unsaved work. Every window has a file of its own and holds a lock beside it for as
//! long as it lives; the system lets go of the lock even when the program crashes. So a file
//! without a holder is work that was left behind, and no window touches the file of another.

use parking_lot::Mutex;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use yc_core::{document::write_project, Project, PROJECT_EXT};

fn folder(data: &Path) -> PathBuf {
    data.join("recovery")
}

/// Takes the lock file. `None` when another window holds it.
fn hold(path: &Path) -> Option<Option<File>> {
    let Ok(f) = File::options().create(true).truncate(false).write(true).open(path) else { return Some(None) };
    match f.try_lock() {
        Ok(()) => Some(Some(f)),
        Err(TryLockError::WouldBlock) => None,
        // A disk that knows no locks: better to offer the work than to hide it.
        Err(TryLockError::Error(_)) => Some(None),
    }
}

fn remove(file: &Path) {
    let _ = std::fs::remove_file(file);
    let mut bak = file.as_os_str().to_owned();
    bak.push(".bak");
    let _ = std::fs::remove_file(bak);
}

/// The file of this window.
pub struct Recovery {
    file: PathBuf,
    lock: Option<File>,
    /// Counts what makes earlier copies worthless. It is held while the file is written or
    /// removed, so a copy that is still on its way cannot come back.
    turn: Arc<Mutex<u64>>,
}

impl Recovery {
    pub fn new(data: &Path) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = folder(data);
        let _ = std::fs::create_dir_all(&dir);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let file = dir.join(format!("{now}-{}-{}.{PROJECT_EXT}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let lock = hold(&file.with_extension("lock")).flatten();
        Self { file, lock, turn: Default::default() }
    }

    /// Writes a copy beside the window's work.
    pub fn keep(&self, p: Arc<Project>) {
        let (file, turn) = (self.file.clone(), self.turn.clone());
        let now = *turn.lock();
        std::thread::spawn(move || {
            let t = turn.lock();
            if *t == now {
                let _ = write_project(&p, &file);
            }
        });
    }

    /// Writes a copy and waits for it.
    pub fn keep_now(&self, p: &Project) -> bool {
        let _t = self.turn.lock();
        write_project(p, &self.file).is_ok()
    }

    /// The work was saved or given up.
    pub fn forget(&self) {
        let mut t = self.turn.lock();
        *t += 1;
        remove(&self.file);
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        self.lock.take();
        let _ = std::fs::remove_file(self.file.with_extension("lock"));
    }
}

/// Work that a window left behind. While this lives no other window offers it.
pub struct Left {
    pub file: PathBuf,
    lock: Option<File>,
}

impl Left {
    /// The user has it, or does not want it.
    pub fn done(mut self) {
        remove(&self.file);
        self.lock.take();
        let _ = std::fs::remove_file(self.file.with_extension("lock"));
    }
}

/// What was left behind, the newest first.
pub fn left(data: &Path) -> Vec<Left> {
    let mut found = Vec::new();
    for p in std::fs::read_dir(folder(data)).into_iter().flatten().flatten().map(|e| e.path()) {
        let lock = p.with_extension("lock");
        match p.extension().and_then(|e| e.to_str()) {
            Some(PROJECT_EXT) => {
                if let Some(l) = hold(&lock) {
                    found.push(Left { file: p, lock: l });
                }
            }
            // The lock of a window that crashed with nothing unsaved.
            Some("lock") if !p.with_extension(PROJECT_EXT).exists() => {
                if let Some(Some(l)) = hold(&p) {
                    drop(l);
                    let _ = std::fs::remove_file(p);
                }
            }
            _ => {}
        }
    }
    // Versions before 0.2 had one file for all windows.
    let old = data.join("recovery").with_extension(PROJECT_EXT);
    if old.exists() {
        if let Some(l) = hold(&old.with_extension("lock")) {
            found.push(Left { file: old, lock: l });
        }
    }
    let age = |l: &Left| l.file.metadata().and_then(|m| m.modified()).ok();
    found.sort_by_key(|l| std::cmp::Reverse(age(l)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yc-recovery-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn windows_leave_the_work_of_others_alone() {
        let d = data("windows");
        let (a, b) = (Recovery::new(&d), Recovery::new(&d));
        assert!(a.keep_now(&Project::new("one")) && b.keep_now(&Project::new("two")));
        // Both live, so nothing was left behind.
        assert!(left(&d).is_empty());
        b.forget();
        assert!(a.file.exists() && !b.file.exists());
        // The first one crashes: its lock goes, its file stays.
        drop(a);
        let l = left(&d);
        assert_eq!(l.len(), 1);
        // While one window asks about it, another one does not.
        assert!(left(&d).is_empty());
        drop(l);
        let l = left(&d).pop().unwrap();
        assert_eq!(yc_core::Document::load(&l.file).unwrap().project().name, "one");
        l.done();
        drop(b);
        assert_eq!(std::fs::read_dir(folder(&d)).unwrap().count(), 0);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_copy_on_its_way_does_not_come_back() {
        let d = data("late");
        let r = Recovery::new(&d);
        for _ in 0..50 {
            r.keep(Arc::new(Project::new("x")));
            r.forget();
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!r.file.exists());
        drop(r);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_file_of_earlier_versions_is_found() {
        let d = data("old");
        write_project(&Project::new("old"), &d.join("recovery.yacut")).unwrap();
        let l = left(&d);
        assert_eq!(l.len(), 1);
        l.into_iter().for_each(Left::done);
        assert!(left(&d).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }
}
