//! Which file a document is bound to, and whether it holds unsaved work.
//!
//! A session can hold several documents over its undo history (`doc.new` and
//! `overlay.capture` start one). Each has an id that travels with the undo
//! snapshots; the binding and the saved content are looked up by it, so saving
//! under a new name applies to every undo step of that document and of no other.

use std::path::Path;
use std::sync::Arc;

use crate::Session;
use crate::history::State;

/// The file a document was opened from or last saved to.
#[derive(Debug, Clone)]
pub(crate) struct FileBinding {
    pub path: String,
    pub format: &'static str,
}

#[derive(Debug, Default)]
pub(crate) struct FileState {
    binding: Option<FileBinding>,
    /// What is safe elsewhere: the content last saved or opened, or the text a
    /// new document was given. It shares the undo snapshots' allocations, and
    /// comparing content means undoing back to it is clean again.
    baseline: Option<State>,
}

impl Session {
    /// Identifies the current document. It changes when another document
    /// replaces this one, and returns if undo brings this one back.
    pub fn document_id(&self) -> u64 {
        self.file
    }

    /// The file the current document is bound to.
    pub fn bound_path(&self) -> Option<&str> {
        self.binding().map(|binding| binding.path.as_str())
    }

    fn binding(&self) -> Option<&FileBinding> {
        self.files.get(&self.file)?.binding.as_ref()
    }

    /// Whether discarding the current document would lose work.
    ///
    /// Settings (language, goals, dictionary, style guide, snippets) count only
    /// for a `.json` document, which stores them; dismissed issues never do.
    pub fn is_dirty(&self) -> bool {
        let state = self.files.get(&self.file);
        let binding = state.and_then(|state| state.binding.as_ref());
        // An empty document with no file holds nothing to lose.
        if binding.is_none() && self.doc.is_empty() {
            return false;
        }
        let Some(saved) = state.and_then(|state| state.baseline.as_ref()) else {
            return true;
        };
        // This runs every frame: the pointer checks spare comparing what an edit
        // never touched.
        if !Arc::ptr_eq(&self.doc, &saved.doc) && self.doc.text() != saved.doc.text() {
            return true;
        }
        match binding.map(|binding| binding.format) {
            Some("docx") => match (&self.rich_docx, &saved.rich_docx) {
                (Some(current), Some(saved)) => differs(current, saved),
                (current, saved) => current.is_some() != saved.is_some(),
            },
            Some("grammarcraft.json") => {
                self.language_tag != saved.language_tag
                    || self.goals != saved.goals
                    || differs(&self.personal_dict, &saved.personal_dict)
                    || differs(&self.style_guide, &saved.style_guide)
                    || differs(&self.snippets, &saved.snippets)
            }
            _ => false,
        }
    }

    /// An id no document of this session has had.
    pub(crate) fn new_document_id(&mut self) -> u64 {
        self.last_file = self.last_file.saturating_add(1);
        self.last_file
    }

    /// Takes the current content as the baseline of a document with no file.
    pub(crate) fn mark_unbound(&mut self) {
        let state = FileState {
            binding: None,
            baseline: Some(self.snapshot()),
        };
        self.files.insert(self.file, state);
    }

    /// Records that the current content is what `path` holds.
    pub(crate) fn mark_saved(&mut self, path: &str, format: &'static str) {
        // Another document bound to this file no longer matches it.
        for (id, state) in &mut self.files {
            if *id != self.file
                && state
                    .binding
                    .as_ref()
                    .is_some_and(|binding| same_file(&binding.path, path))
            {
                *state = FileState::default();
            }
        }
        let state = FileState {
            binding: Some(FileBinding {
                path: path.to_owned(),
                format,
            }),
            baseline: Some(self.snapshot()),
        };
        self.files.insert(self.file, state);
    }

    /// Forgets documents that neither the session nor its history can show.
    pub(crate) fn prune_files(&mut self) {
        let mut live: std::collections::HashSet<u64> = self.history.files().collect();
        live.insert(self.file);
        self.files.retain(|id, _| live.contains(id));
    }
}

/// Content inequality, without reading contents that are one allocation.
fn differs<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    !Arc::ptr_eq(a, b) && a != b
}

fn same_file(a: &str, b: &str) -> bool {
    a == b
        || matches!(
            (Path::new(a).canonicalize(), Path::new(b).canonicalize()),
            (Ok(a), Ok(b)) if a == b
        )
}
