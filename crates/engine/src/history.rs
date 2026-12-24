//! Undo/redo history: snapshots that share unchanged parts, bounded by a step
//! count and by the bytes they keep alive.

use std::collections::{HashMap, VecDeque};
use std::mem::{size_of, size_of_val};
use std::sync::Arc;

use craft_wordmodel::{Block, Document as WordDoc};
use grammarcraft_core::{
    Document, IgnoredIssueSet, MAX_UNDO_STEPS, PersonalDictionary, SnippetCatalog, StyleGuide,
    WritingGoals,
};

/// Bytes undo and redo may keep alive together. The nearest step is kept even
/// when it alone is larger.
const HISTORY_BYTE_BUDGET: usize = 32 * 1024 * 1024;

/// Everything undo restores. Cloning copies pointers, not contents.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct State {
    /// Which document this is. The file it is bound to is looked up by it, so
    /// undo and redo can never pair one document with another's file.
    pub file: u64,
    pub doc: Arc<Document>,
    pub rich_docx: Option<Arc<WordDoc>>,
    pub goals: WritingGoals,
    pub language_tag: String,
    pub personal_dict: Arc<PersonalDictionary>,
    pub ignored: Arc<IgnoredIssueSet>,
    pub style_guide: Arc<StyleGuide>,
    pub snippets: Arc<SnippetCatalog>,
}

impl State {
    /// Points equal parts at `current`'s copy, so a step only owns what it changed.
    /// The rich document is left alone: equality ignores the markup kept from the
    /// file it came from.
    pub(crate) fn share_unchanged(&mut self, current: &Self) {
        share(&mut self.doc, &current.doc);
        share(&mut self.personal_dict, &current.personal_dict);
        share(&mut self.ignored, &current.ignored);
        share(&mut self.style_guide, &current.style_guide);
        share(&mut self.snippets, &current.snippets);
    }

    /// Visits each shared allocation this state holds, with a way to estimate its size.
    fn parts(&self, visit: &mut dyn FnMut(usize, &dyn Fn() -> usize)) {
        visit(address(&self.doc), &|| {
            size_of::<Document>() + self.doc.len_bytes()
        });
        // Dictionary and ignored entries are private: estimate by count.
        visit(address(&self.personal_dict), &|| {
            self.personal_dict.len() * 64
        });
        visit(address(&self.ignored), &|| self.ignored.len() * 128);
        visit(address(&self.style_guide), &|| self.style_guide.len() * 512);
        visit(address(&self.snippets), &|| {
            self.snippets
                .list()
                .iter()
                .map(|s| size_of_val(*s) + s.prefix.len() + s.title.len() + s.body.len())
                .sum()
        });
        let Some(word) = &self.rich_docx else {
            return;
        };
        let stories = std::iter::once(&word.body).chain(word.parts.values().map(|p| &p.blocks));
        visit(address(word), &|| {
            size_of::<WordDoc>()
                + stories
                    .clone()
                    .map(|blocks| size_of_val(blocks.as_slice()))
                    .sum::<usize>()
        });
        for block in stories.clone().flatten() {
            visit(address(block), &|| block_bytes(block));
        }
        for bytes in word.media.values().chain(word.passthrough.values()) {
            visit(address(bytes), &|| bytes.len());
        }
    }
}

fn share<T: PartialEq>(next: &mut Arc<T>, current: &Arc<T>) {
    if **next == **current {
        *next = Arc::clone(current);
    }
}

fn address<T>(part: &Arc<T>) -> usize {
    Arc::as_ptr(part).cast::<u8>().addr()
}

fn block_bytes(block: &Block) -> usize {
    let own = size_of::<Block>();
    match block {
        Block::Para(para) => own + para.text.len() + size_of_val(para.runs.as_slice()),
        Block::Table(table) => {
            own + table
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .flat_map(|cell| &cell.blocks)
                .map(|inner| block_bytes(inner))
                .sum::<usize>()
        }
    }
}

/// The undo and redo stacks, with a running count of the bytes they keep alive.
#[derive(Debug)]
pub(crate) struct History {
    undo: VecDeque<State>,
    redo: VecDeque<State>,
    /// Address of each held allocation -> (states holding it, its size).
    held: HashMap<usize, (usize, usize)>,
    bytes: usize,
    budget: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::with_budget(HISTORY_BYTE_BUDGET)
    }
}

impl History {
    fn with_budget(budget: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            held: HashMap::new(),
            bytes: 0,
            budget,
        }
    }

    pub(crate) fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub(crate) fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// The documents that undo or redo can bring back.
    pub(crate) fn files(&self) -> impl Iterator<Item = u64> {
        self.undo.iter().chain(&self.redo).map(|state| state.file)
    }

    /// Records the state a change replaced; redo no longer applies.
    pub(crate) fn record(&mut self, before: State) {
        while let Some(state) = self.redo.pop_front() {
            self.release(&state);
        }
        self.push_undo(before);
        self.trim();
    }

    /// Returns the previous state and keeps `current` for redo.
    pub(crate) fn undo(&mut self, current: State) -> Option<State> {
        let previous = self.undo.pop_back()?;
        self.release(&previous);
        self.hold(&current);
        self.redo.push_back(current);
        self.trim();
        Some(previous)
    }

    /// Returns the next state and keeps `current` for undo.
    pub(crate) fn redo(&mut self, current: State) -> Option<State> {
        let next = self.redo.pop_back()?;
        self.release(&next);
        self.push_undo(current);
        self.trim();
        Some(next)
    }

    fn push_undo(&mut self, state: State) {
        self.hold(&state);
        self.undo.push_back(state);
    }

    /// Drops the steps furthest from the present until both limits hold.
    fn trim(&mut self) {
        while self.undo.len() > MAX_UNDO_STEPS || (self.bytes > self.budget && self.undo.len() > 1)
        {
            let Some(state) = self.undo.pop_front() else {
                break;
            };
            self.release(&state);
        }
        while self.bytes > self.budget && self.redo.len() > 1 {
            let Some(state) = self.redo.pop_front() else {
                break;
            };
            self.release(&state);
        }
    }

    fn hold(&mut self, state: &State) {
        let Self { held, bytes, .. } = self;
        state.parts(&mut |address, size| {
            let entry = held.entry(address).or_insert_with(|| {
                let size = size();
                *bytes = bytes.saturating_add(size);
                (0, size)
            });
            entry.0 += 1;
        });
    }

    /// Must run while `state` is still alive, so its addresses cannot be reused.
    fn release(&mut self, state: &State) {
        let Self { held, bytes, .. } = self;
        state.parts(&mut |address, _| {
            if let Some(entry) = held.get_mut(&address) {
                entry.0 = entry.0.saturating_sub(1);
                if entry.0 == 0 {
                    *bytes = bytes.saturating_sub(entry.1);
                    held.remove(&address);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(text: &str) -> State {
        let mut doc = Document::new();
        doc.set_text(text).expect("text");
        State {
            file: 0,
            doc: Arc::new(doc),
            rich_docx: Some(Arc::new(WordDoc::from_text(text))),
            goals: WritingGoals::default(),
            language_tag: "en-US".to_owned(),
            personal_dict: Arc::default(),
            ignored: Arc::default(),
            style_guide: Arc::default(),
            snippets: Arc::default(),
        }
    }

    #[test]
    fn the_nearest_step_survives_a_budget_it_exceeds() {
        let mut history = History::with_budget(1);
        history.record(state("first"));
        history.record(state("second"));
        assert_eq!(history.undo_len(), 1);
        let previous = history.undo(state("third")).expect("one undo");
        assert_eq!(previous.doc.text(), "second");
        assert_eq!(history.redo_len(), 1);
    }

    #[test]
    fn shared_parts_are_counted_once_and_released_with_their_last_holder() {
        let mut history = History::default();
        let shared = state("shared");
        history.record(shared.clone());
        let once = history.bytes;
        history.record(shared.clone());
        assert_eq!(history.bytes, once);
        let _ = history.undo(state("now"));
        let _ = history.undo(state("later"));
        history.record(shared);
        assert_eq!((history.undo_len(), history.redo_len()), (1, 0));
        assert_eq!(history.bytes, once);
    }
}
