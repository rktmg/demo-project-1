// SPDX-License-Identifier: GPL-3.0-or-later
//! An open project: undo steps, gestures, loading and saving.

use crate::edit::{EditError, EditResult};
use crate::model::{Project, FORMAT};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_UNDO: usize = 500;

struct Gesture {
    name: String,
    base: Arc<Project>,
}

pub struct Document {
    project: Arc<Project>,
    pub path: Option<PathBuf>,
    undo: Vec<(String, Arc<Project>)>,
    redo: Vec<(String, Arc<Project>)>,
    gesture: Option<Gesture>,
    saved: Arc<Project>,
    /// Grows with every change of the project's content.
    revision: u64,
}

impl Document {
    pub fn new(project: Project) -> Self {
        let project = Arc::new(project);
        Self {
            saved: project.clone(),
            project,
            path: None,
            undo: Vec::new(),
            redo: Vec::new(),
            gesture: None,
            revision: 1,
        }
    }

    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_modified(&self) -> bool {
        !Arc::ptr_eq(&self.project, &self.saved) && *self.project != *self.saved
    }

    fn replace(&mut self, p: Arc<Project>) {
        self.project = p;
        self.revision += 1;
    }

    /// Runs `f` on a copy. An error or an unchanged project leaves no trace, so a command can
    /// fail half way through without breaking anything.
    pub fn edit<R>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut Project) -> EditResult<R>,
    ) -> EditResult<R> {
        if self.gesture.is_some() {
            return Err(EditError::Busy);
        }
        let mut next = (*self.project).clone();
        let r = f(&mut next)?;
        if next != *self.project {
            self.push_undo(name.to_string(), self.project.clone());
            self.replace(Arc::new(next));
        }
        Ok(r)
    }

    fn push_undo(&mut self, name: String, p: Arc<Project>) {
        self.undo.push((name, p));
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// A drag: every `update` starts over from the project as it was at `begin`, so dragging
    /// over other clips and back restores them. The whole drag is one undo step.
    pub fn begin(&mut self, name: &str) {
        if self.gesture.is_none() {
            self.gesture = Some(Gesture { name: name.into(), base: self.project.clone() });
        }
    }

    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    pub fn gesture_base(&self) -> Option<&Arc<Project>> {
        self.gesture.as_ref().map(|g| &g.base)
    }

    pub fn update<R>(&mut self, f: impl FnOnce(&mut Project) -> EditResult<R>) -> EditResult<R> {
        let base = self.gesture.as_ref().ok_or(EditError::Busy)?.base.clone();
        let mut next = (*base).clone();
        let r = f(&mut next)?;
        if next != *self.project {
            self.replace(if next == *base { base } else { Arc::new(next) });
        }
        Ok(r)
    }

    pub fn commit(&mut self) {
        if let Some(g) = self.gesture.take() {
            if *g.base != *self.project {
                self.push_undo(g.name, g.base);
            }
        }
    }

    pub fn cancel(&mut self) {
        if let Some(g) = self.gesture.take() {
            self.replace(g.base);
        }
    }

    pub fn undo_name(&self) -> Option<&str> {
        self.undo.last().map(|u| u.0.as_str())
    }

    pub fn redo_name(&self) -> Option<&str> {
        self.redo.last().map(|u| u.0.as_str())
    }

    pub fn undo(&mut self) -> bool {
        self.commit();
        let Some((name, p)) = self.undo.pop() else { return false };
        self.redo.push((name, self.project.clone()));
        self.replace(p);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.commit();
        let Some((name, p)) = self.redo.pop() else { return false };
        self.undo.push((name, self.project.clone()));
        self.replace(p);
        true
    }

    /// Switching the timeline shown is not an undo step.
    pub fn set_active(&mut self, index: usize) {
        if index < self.project.timelines.len() && index != self.project.active {
            self.commit();
            let mut p = (*self.project).clone();
            p.active = index;
            self.replace(Arc::new(p));
        }
    }

    // ---- files ----

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let head: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("Not a project file: {e}"))?;
        match head.get("format").and_then(|f| f.as_u64()) {
            None => return Err("Not a project file".into()),
            Some(f) if f > FORMAT as u64 => {
                return Err(format!("This project was saved by a newer version (format {f})"))
            }
            _ => {}
        }
        let mut p: Project =
            serde_json::from_value(head).map_err(|e| format!("Damaged project file: {e}"))?;
        p.format = FORMAT;
        p.repair();
        p.relocate(path);
        let mut d = Self::new(p);
        d.path = Some(path.to_path_buf());
        Ok(d)
    }

    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        self.commit();
        let mut p = (*self.project).clone();
        p.relativize(path);
        if let Some(stem) = path.file_stem() {
            p.name = stem.to_string_lossy().into_owned();
        }
        write_project(&p, path)?;
        self.project = Arc::new(p);
        self.saved = self.project.clone();
        self.revision += 1;
        self.path = Some(path.to_path_buf());
        Ok(())
    }

    /// Marks a recovered project as not saved yet.
    pub fn mark_unsaved(&mut self) {
        self.saved = Arc::new(Project::new(""));
    }
}

/// Writes next to the target and renames, so a crash or a full disk never damages the old file.
/// The previous version stays as `.bak`.
pub fn write_project(p: &Project, path: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let text = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp-save");
    let mut f = std::fs::File::create(&tmp).map_err(err)?;
    f.write_all(text.as_bytes()).map_err(err)?;
    f.sync_all().map_err(err)?;
    drop(f);
    if path.exists() {
        // The copy is made beside the old one as well and takes its place when it is complete.
        let beside = |end: &str| {
            let mut p = path.as_os_str().to_owned();
            p.push(end);
            std::path::PathBuf::from(p)
        };
        let part = beside(".bak-save");
        let copied = std::fs::copy(path, &part).and_then(|_| std::fs::File::options().write(true).open(&part)?.sync_all());
        if copied.and_then(|_| std::fs::rename(&part, beside(".bak"))).is_err() {
            let _ = std::fs::remove_file(&part);
        }
    }
    std::fs::rename(&tmp, path).map_err(err)
}
