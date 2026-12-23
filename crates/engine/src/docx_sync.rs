//! Keeps the rich `.docx` document in step with edits made to its plain text.
//!
//! The body is mapped to the plain text paragraph by paragraph ([`TextMap`]), the change is
//! reduced to small hunks, and each hunk is applied inside the paragraphs it touches, so runs,
//! inline objects and tables outside the changed characters stay as they are. A change that
//! cannot be expressed that way is refused; the caller then keeps its document untouched.

use std::ops::Range;

use craft_wordmodel::{
    Block, Blocks, CharProps, Document as WordDoc, InlineObject, Paragraph, Path, StoryRef, para,
    para_block,
};

use crate::CmdError;

/// Same depth at which the text extraction stops descending into tables.
const MAX_DEPTH: usize = 16;

/// Largest number of inserted plus deleted tokens the diff searches for; bounds its memory to
/// about `MAX_DIFF_COST²` integers.
const MAX_DIFF_COST: usize = 2000;

/// Replaces the bytes `range` of the plain text with `text`.
#[derive(Clone)]
struct Hunk<'a> {
    range: Range<usize>,
    text: &'a str,
}

/// Where one paragraph's text sits in the plain text.
struct Segment {
    start: usize,
    end: usize,
    path: Path,
}

struct TextMap {
    text: String,
    segments: Vec<Segment>,
}

impl TextMap {
    fn new(word_doc: &WordDoc) -> Self {
        let mut map = Self {
            text: String::new(),
            segments: Vec::new(),
        };
        map.walk(&word_doc.body, &mut Vec::new(), 0);
        if map.text.ends_with('\n') {
            map.text.pop();
        }
        let len = map.text.len();
        for segment in &mut map.segments {
            segment.end = segment.end.min(len);
        }
        map
    }

    /// Mirrors the plain-text extraction of `craft-wordmodel`.
    fn walk(&mut self, blocks: &Blocks, prefix: &mut Vec<u32>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for (index, block) in blocks.iter().enumerate() {
            prefix.push(index as u32);
            match &**block {
                Block::Para(p) => {
                    let start = self.text.len();
                    self.text.push_str(&p.plain_text());
                    self.segments.push(Segment {
                        start,
                        end: self.text.len(),
                        path: Path(prefix.clone()),
                    });
                    self.text.push('\n');
                }
                Block::Table(table) => {
                    for (row_index, row) in table.rows.iter().enumerate() {
                        for (cell_index, cell) in row.cells.iter().enumerate() {
                            if cell_index > 0 {
                                self.text.push('\t');
                            }
                            let base = self.text.len();
                            let first = self.segments.len();
                            prefix.push(row_index as u32);
                            prefix.push(cell_index as u32);
                            self.walk(&cell.blocks, prefix, depth + 1);
                            prefix.pop();
                            prefix.pop();
                            let tail = self.text.split_off(base);
                            self.text
                                .push_str(&tail.trim_end_matches('\n').replace('\n', " "));
                            let end = self.text.len();
                            // Paragraphs trimmed away with the trailing breaks are not shown.
                            let mut shown = self.segments.split_off(first);
                            shown.retain(|s| s.start <= end);
                            for segment in &mut shown {
                                segment.end = segment.end.min(end);
                            }
                            self.segments.append(&mut shown);
                        }
                        self.text.push('\n');
                    }
                }
            }
            prefix.pop();
        }
    }

    /// The segment holding byte `offset`.
    fn at(&self, offset: usize) -> Option<&Segment> {
        let after = self.segments.partition_point(|s| s.start <= offset);
        self.segments
            .get(after.checked_sub(1)?)
            .filter(|s| offset <= s.end)
    }
}

/// Applies non-overlapping replacements, given as byte spans of `before_text` in any order.
pub(crate) fn sync_spans(
    word_doc: &mut WordDoc,
    before_text: &str,
    spans: &[(usize, usize, &str)],
) -> Result<(), CmdError> {
    let mut sorted = spans.to_vec();
    sorted.sort_by_key(|&(start, end, _)| (start, end));
    let mut after = String::with_capacity(before_text.len());
    let mut copied = 0usize;
    for &(start, end, replacement) in &sorted {
        let (Some(kept), Some(_)) = (before_text.get(copied..start), before_text.get(start..end))
        else {
            return Err(refuse("the edited range does not match the document"));
        };
        after.push_str(kept);
        after.push_str(replacement);
        copied = end;
    }
    after.push_str(before_text.get(copied..).unwrap_or_default());

    // Line ends are `\n` in the rich document, so offsets move back past every removed `\r`.
    let returns: Vec<usize> = before_text.match_indices("\r\n").map(|(i, _)| i).collect();
    let shift = |offset: usize| offset - returns.partition_point(|&i| i < offset);
    let replacements: Vec<String> = sorted.iter().map(|s| s.2.replace("\r\n", "\n")).collect();
    let before = before_text.replace("\r\n", "\n");
    let mut hunks = Vec::new();
    for (&(start, end, _), replacement) in sorted.iter().zip(&replacements) {
        let (start, end) = (shift(start), shift(end));
        let old = before
            .get(start..end)
            .ok_or_else(|| refuse("the edited range splits a line end"))?;
        match diff(old, replacement) {
            Some(inner) => hunks.extend(inner.into_iter().map(|h| Hunk {
                range: h.range.start + start..h.range.end + start,
                text: h.text,
            })),
            None => return Err(too_large()),
        }
    }
    apply(word_doc, &before, &after.replace("\r\n", "\n"), hunks)
}

/// Turns the text of `word_doc`, which reads `before_text`, into `new_text`.
pub(crate) fn sync_full_text(
    word_doc: &mut WordDoc,
    before_text: &str,
    new_text: &str,
) -> Result<(), CmdError> {
    if before_text == new_text {
        return Ok(());
    }
    let mut before = before_text.replace("\r\n", "\n");
    let after = new_text.replace("\r\n", "\n");
    // A document with no visible text is shown as empty, whatever blank paragraphs it has.
    if before.is_empty() {
        let shown = word_doc.plain_text(StoryRef::Body);
        if shown.trim().is_empty() {
            before = shown;
        }
    }
    let hunks = match diff(&before, &after) {
        Some(hunks) => hunks,
        None => diff_by_line(&before, &after).ok_or_else(too_large)?,
    };
    apply(word_doc, &before, &after, hunks)
}

fn refuse(reason: &str) -> CmdError {
    CmdError::Failed(format!(
        "this change cannot be applied to the .docx without damaging it: {reason}. \
         Nothing was changed."
    ))
}

fn too_large() -> CmdError {
    refuse("too much changed at once; apply it in smaller steps")
}

fn apply(
    word_doc: &mut WordDoc,
    before: &str,
    after: &str,
    hunks: Vec<Hunk<'_>>,
) -> Result<(), CmdError> {
    let map = TextMap::new(word_doc);
    if map.text != before {
        return Err(refuse("the editor text and the document differ"));
    }
    // Last first, so the offsets of the hunks still to come stay valid.
    let mut rest = hunks.as_slice();
    while let Some((last, others)) = rest.split_last() {
        // A soft break may be deleted inside its paragraph; a typed line end starts one.
        let inside = map
            .at(last.range.start)
            .filter(|s| !last.text.contains('\n') && last.range.end <= s.end);
        let Some(segment) = inside else {
            apply_across(word_doc, &map, before, last)?;
            rest = others;
            continue;
        };
        // All the changes of one paragraph are made in one pass over it.
        let from = others
            .iter()
            .rposition(|h| h.text.contains('\n') || h.range.start < segment.start)
            .map_or(0, |i| i + 1);
        let edits: Vec<(Range<usize>, &str)> = rest
            .iter()
            .skip(from)
            .map(|h| {
                let local = h.range.start - segment.start..h.range.end - segment.start;
                (local, h.text)
            })
            .collect();
        let target = word_doc
            .para_mut(StoryRef::Body, &segment.path)
            .map_err(|_| refuse("a paragraph is missing"))?;
        edit_para(target, &edits)?;
        rest = rest.get(..from).unwrap_or_default();
    }
    if word_doc.plain_text(StoryRef::Body) != after {
        return Err(refuse("the result would not match the editor text"));
    }
    Ok(())
}

/// Applies a change that reaches beyond one paragraph.
fn apply_across(
    word_doc: &mut WordDoc,
    map: &TextMap,
    before: &str,
    hunk: &Hunk<'_>,
) -> Result<(), CmdError> {
    let Range { start, end } = hunk.range;
    let old = before.get(start..end).unwrap_or_default();
    if !hunk.text.contains('\n') && !old.contains('\n') {
        return Err(refuse("it crosses a table cell or a cell's paragraphs"));
    }

    // Paragraphs are added or removed. The same edit can often be written one line end earlier
    // or later (`new\n` here or `\nnew` there), so try those next to a table.
    let mut candidates = vec![hunk.clone()];
    let mut rotated = String::new();
    let mut rotated_back = String::new();
    let left_ok = start > 0
        && before.get(start - 1..start) == Some("\n")
        && (old.is_empty() || old.ends_with('\n'))
        && (hunk.text.is_empty() || hunk.text.ends_with('\n'));
    let right_ok = before.get(end..end + 1) == Some("\n")
        && (old.is_empty() || old.starts_with('\n'))
        && (hunk.text.is_empty() || hunk.text.starts_with('\n'));
    if left_ok {
        if let Some(head) = hunk.text.strip_suffix('\n') {
            rotated_back.push('\n');
            rotated_back.push_str(head);
        }
        candidates.push(Hunk {
            range: start - 1..end - 1,
            text: &rotated_back,
        });
    }
    if right_ok {
        if let Some(tail) = hunk.text.strip_prefix('\n') {
            rotated.push_str(tail);
            rotated.push('\n');
        }
        candidates.push(Hunk {
            range: start + 1..end + 1,
            text: &rotated,
        });
    }
    for candidate in &candidates {
        let (Some(first), Some(last)) =
            (map.at(candidate.range.start), map.at(candidate.range.end))
        else {
            continue;
        };
        let (&[i], &[j]) = (first.path.0.as_slice(), last.path.0.as_slice()) else {
            continue;
        };
        let (i, j) = (i as usize, j as usize);
        let only_paragraphs = word_doc
            .body
            .get(i..=j)
            .is_some_and(|blocks| blocks.iter().all(|b| b.as_para().is_some()));
        if only_paragraphs {
            return replace_across(
                &mut word_doc.body,
                i..j + 1,
                candidate.range.start - first.start,
                candidate.range.end - last.start,
                candidate.text,
            );
        }
    }
    Err(refuse(
        "it would add, remove or join lines in or across a table",
    ))
}

/// A piece of a paragraph that shows text: a character, or an object with its own text.
struct Atom {
    plain: Range<usize>,
    raw: Range<usize>,
    object: bool,
}

fn atoms(p: &Paragraph) -> Vec<Atom> {
    let mut plain = 0usize;
    let mut objects = p.objects.iter();
    let mut out = Vec::with_capacity(p.text.len());
    for (raw, ch) in p.text.char_indices() {
        let object = ch == para::OBJ;
        let len = if object {
            objects.next().map_or(0, |o| o.plain_text().len())
        } else {
            ch.len_utf8()
        };
        if len > 0 {
            out.push(Atom {
                plain: plain..plain + len,
                raw: raw..raw + ch.len_utf8(),
                object,
            });
            plain += len;
        }
    }
    out
}

/// The raw byte range standing for the plain range `range`. Zero-width objects at either edge
/// stay outside it.
fn raw_range(atoms: &[Atom], range: Range<usize>) -> Result<Range<usize>, CmdError> {
    let Range { start, end } = range;
    if start > end || end > atoms.last().map_or(0, |a| a.plain.end) {
        return Err(refuse("the edited range does not match the document"));
    }
    let first = atoms.partition_point(|a| a.plain.end <= start);
    let last = atoms.partition_point(|a| a.plain.end < end);
    let inside = |index: usize, offset: usize| {
        atoms
            .get(index)
            .is_some_and(|a| a.plain.start < offset && offset < a.plain.end)
    };
    let overlaps_object = atoms
        .iter()
        .skip(first)
        .take_while(|a| a.plain.start < end)
        .any(|a| a.object);
    if inside(first, start) || inside(last, end) || (start < end && overlaps_object) {
        return Err(refuse(
            "it changes the text of a field, equation or similar object",
        ));
    }
    if start == end {
        // Right after the last visible character before the insertion.
        let at = first
            .checked_sub(1)
            .and_then(|i| atoms.get(i))
            .map_or(0, |a| a.raw.end);
        return Ok(at..at);
    }
    match (atoms.get(first), atoms.get(last)) {
        (Some(a), Some(b)) => Ok(a.raw.start..b.raw.end),
        _ => Err(refuse("the edited range does not match the document")),
    }
}

/// Reads a paragraph from left to right, once.
struct Reader<'a> {
    text: &'a str,
    runs: Vec<(Range<usize>, &'a CharProps)>,
    run: usize,
    at: usize,
    objects: std::slice::Iter<'a, InlineObject>,
}

impl<'a> Reader<'a> {
    fn new(p: &'a Paragraph) -> Self {
        Self {
            text: &p.text,
            runs: p.run_ranges().collect(),
            run: 0,
            at: 0,
            objects: p.objects.iter(),
        }
    }

    /// The formatting of the character at the read position.
    fn next_props(&mut self) -> Option<&'a CharProps> {
        while self.runs.get(self.run).is_some_and(|r| r.0.end <= self.at) {
            self.run += 1;
        }
        self.runs.get(self.run).map(|r| r.1)
    }

    /// Reads up to byte `to` into `out`; deleted text keeps only its objects without text.
    fn copy(&mut self, to: usize, out: &mut Paragraph, deleted: bool) {
        while self.at < to {
            let Some(props) = self.next_props() else {
                return;
            };
            let end = self.runs.get(self.run).map_or(to, |r| r.0.end.min(to));
            let piece = self.text.get(self.at..end).unwrap_or_default();
            for (index, part) in piece.split(para::OBJ).enumerate() {
                if index > 0
                    && let Some(object) = self.objects.next()
                    && (!deleted || object.plain_text().is_empty())
                {
                    out.push_object(object.clone(), props);
                }
                if !deleted {
                    out.push_text(part, props);
                }
            }
            self.at = end;
        }
    }
}

/// Replaces plain ranges of one paragraph, given in order; objects without text inside them stay.
fn edit_para(p: &mut Paragraph, edits: &[(Range<usize>, &str)]) -> Result<(), CmdError> {
    let atoms = atoms(p);
    let mut out = shell(p);
    let mut reader = Reader::new(p);
    let mut emptied = None;
    for (local, text) in edits {
        let raw = raw_range(&atoms, local.clone())?;
        reader.copy(raw.start, &mut out, false);
        // Typing continues the formatting on the left; a replacement keeps that of what it
        // replaces.
        let left = out.runs.last().map(|run| run.props.clone());
        let right = reader.next_props().cloned();
        let props = if raw.is_empty() {
            left.or(right)
        } else {
            right
        }
        .unwrap_or_else(|| p.mark.clone());
        out.push_text(text, &props);
        reader.copy(raw.end, &mut out, true);
        emptied.get_or_insert(props);
    }
    reader.copy(p.text.len(), &mut out, false);
    if out.is_empty()
        && let Some(mut mark) = emptied
    {
        (mark.ins, mark.del, mark.fmt_change) = (p.mark.ins, p.mark.del, p.mark.fmt_change.clone());
        out.mark = mark;
    }
    out.section = p.section.take();
    *p = out;
    Ok(())
}

fn props_for(p: &Paragraph, raw: &Range<usize>) -> CharProps {
    if raw.is_empty() {
        p.props_at(raw.start).clone()
    } else {
        p.props_of_char(raw.start).clone()
    }
}

/// Appends the content of `source` to `target`, keeping formatting and objects.
fn append(target: &mut Paragraph, source: &Paragraph) {
    let mut objects = source.objects.iter();
    for (range, props) in source.run_ranges() {
        let mut rest = source.text.get(range).unwrap_or_default();
        while let Some(at) = rest.find(para::OBJ) {
            target.push_text(rest.get(..at).unwrap_or_default(), props);
            if let Some(object) = objects.next() {
                target.push_object(object.clone(), props);
            }
            rest = rest.get(at + para::OBJ.len_utf8()..).unwrap_or_default();
        }
        target.push_text(rest, props);
    }
}

/// The objects without text in a fragment being deleted; one with text refuses the edit.
fn survivors(
    fragment: &Paragraph,
    out: &mut Vec<(InlineObject, CharProps)>,
) -> Result<(), CmdError> {
    for (at, object) in fragment.objects_with_offsets() {
        if !object.plain_text().is_empty() {
            return Err(refuse("it removes a field, equation or similar object"));
        }
        out.push((object.clone(), fragment.props_of_char(at).clone()));
    }
    Ok(())
}

/// An empty paragraph with the properties of `like`.
fn shell(like: &Paragraph) -> Paragraph {
    let mut p = Paragraph::new();
    p.props = like.props.clone();
    p.mark = like.mark.clone();
    p
}

/// New text must not turn into another heading.
fn drop_heading(p: &mut Paragraph) {
    if p.props
        .style
        .as_deref()
        .is_some_and(|s| s.starts_with("Heading"))
    {
        p.props.style = None;
    }
}

/// Replaces everything from `start` in the first paragraph of `blocks` to `end` in the last one
/// with `text`, whose lines become paragraphs.
fn replace_across(
    body: &mut Blocks,
    blocks: Range<usize>,
    start: usize,
    end: usize,
    text: &str,
) -> Result<(), CmdError> {
    let mut paras: Vec<Paragraph> = body
        .get(blocks.clone())
        .unwrap_or_default()
        .iter()
        .filter_map(|b| b.as_para().cloned())
        .collect();
    let failed = |_| refuse("a paragraph could not be split");
    let count = paras.len();
    if paras
        .iter()
        .take(count.saturating_sub(1))
        .any(|p| count > 1 && p.section.is_some())
    {
        return Err(refuse("it removes a section break"));
    }
    let mut kept = Vec::new();
    let (mut head, mut tail, props);
    if count == 1 {
        head = paras
            .pop()
            .ok_or_else(|| refuse("a paragraph is missing"))?;
        let raw = raw_range(&atoms(&head), start..end)?;
        props = props_for(&head, &raw);
        let mut middle = head.split_off(raw.start).map_err(failed)?;
        tail = middle.split_off(raw.len()).map_err(failed)?;
        survivors(&middle, &mut kept)?;
    } else {
        let mut last = paras
            .pop()
            .ok_or_else(|| refuse("a paragraph is missing"))?;
        let mut rest = paras.into_iter();
        head = rest
            .next()
            .ok_or_else(|| refuse("a paragraph is missing"))?;
        let head_len = head.plain_text().len();
        let from = raw_range(&atoms(&head), start..head_len)?;
        props = props_for(&head, &from);
        let removed = head.split_off(from.start).map_err(failed)?;
        survivors(&removed, &mut kept)?;
        for p in rest {
            survivors(&p, &mut kept)?;
        }
        let to = if end == 0 {
            0
        } else {
            raw_range(&atoms(&last), 0..end)?.end
        };
        tail = last.split_off(to).map_err(failed)?;
        survivors(&last, &mut kept)?;
    }

    let mut lines = text.split('\n');
    let first_line = lines.next().unwrap_or_default();
    let more: Vec<&str> = lines.collect();
    let add_kept = |p: &mut Paragraph, kept: &[(InlineObject, CharProps)]| {
        for (object, object_props) in kept {
            p.push_object(object.clone(), object_props);
        }
    };
    let mut result = Vec::with_capacity(more.len() + 1);
    if let Some((last_line, middle_lines)) = more.split_last() {
        let tail_has_text = !tail.is_empty();
        if head.is_empty() && tail_has_text {
            drop_heading(&mut head);
        }
        let mut new_last = shell(&tail);
        new_last.section = tail.section.take();
        if !tail_has_text && !head.is_empty() {
            drop_heading(&mut new_last);
        }
        head.push_text(first_line, &props);
        add_kept(&mut head, &kept);
        for line in middle_lines {
            let mut p = shell(&head);
            drop_heading(&mut p);
            p.push_text(line, &props);
            result.push(p);
        }
        new_last.push_text(last_line, &props);
        append(&mut new_last, &tail);
        result.insert(0, head);
        result.push(new_last);
    } else {
        // Joined into one paragraph, which takes the properties of whichever side has content.
        let mut joined = if head.is_empty() && count > 1 {
            let mut p = shell(&tail);
            append(&mut p, &head);
            p
        } else {
            head
        };
        joined.section = tail.section.take();
        joined.push_text(first_line, &props);
        add_kept(&mut joined, &kept);
        append(&mut joined, &tail);
        result.push(joined);
    }
    body.splice(blocks, result.into_iter().map(para_block));
    Ok(())
}

/// Words, and every other character on its own.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut word = None;
    for (at, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            word.get_or_insert(at);
            continue;
        }
        if let Some(from) = word.take() {
            out.extend(text.get(from..at));
        }
        out.extend(text.get(at..at + ch.len_utf8()));
    }
    if let Some(from) = word {
        out.extend(text.get(from..));
    }
    out
}

/// The changed regions between two texts, in order, or `None` when they differ by more than
/// [`MAX_DIFF_COST`] tokens. Myers' O(ND) diff.
fn diff<'a>(old: &str, new: &'a str) -> Option<Vec<Hunk<'a>>> {
    // Equal leading and trailing lines need no tokens.
    let prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(x, y)| x == y)
        .count();
    let start = old
        .bytes()
        .take(prefix)
        .rposition(|b| b == b'\n')
        .map_or(0, |i| i + 1);
    let suffix = old
        .bytes()
        .skip(start)
        .rev()
        .zip(new.bytes().skip(start).rev())
        .take_while(|(x, y)| x == y)
        .count();
    let cut = old.len() - suffix;
    let old_end = old
        .bytes()
        .skip(cut)
        .position(|b| b == b'\n')
        .map_or(old.len(), |i| cut + i);
    let new_end = new.len() - (old.len() - old_end);
    let mut hunks = diff_tokens(old.get(start..old_end)?, new.get(start..new_end)?)?;
    for hunk in &mut hunks {
        hunk.range = hunk.range.start + start..hunk.range.end + start;
    }
    Some(hunks)
}

fn diff_tokens<'a>(old: &str, new: &'a str) -> Option<Vec<Hunk<'a>>> {
    let (a, b) = (tokens(old), tokens(new));
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a
        .iter()
        .skip(head)
        .rev()
        .zip(b.iter().skip(head).rev())
        .take_while(|(x, y)| x == y)
        .count();
    let a_mid = a.get(head..a.len() - tail)?;
    let b_mid = b.get(head..b.len() - tail)?;
    let changes = changed_runs(a_mid, b_mid)?;

    let offsets = |list: &[&str]| {
        let mut at = 0usize;
        let mut out = vec![0usize];
        out.extend(list.iter().map(|t| {
            at += t.len();
            at
        }));
        out
    };
    let (a_at, b_at) = (offsets(&a), offsets(&b));
    let mut hunks = Vec::with_capacity(changes.len());
    for (x, y) in changes {
        let from = *a_at.get(head + x.start)?;
        let to = *a_at.get(head + x.end)?;
        let text = new.get(*b_at.get(head + y.start)?..*b_at.get(head + y.end)?)?;
        hunks.push(trim(
            old,
            Hunk {
                range: from..to,
                text,
            },
        )?);
    }
    Some(hunks)
}

/// Drops the characters a hunk does not really change.
fn trim<'a>(old: &str, hunk: Hunk<'a>) -> Option<Hunk<'a>> {
    let was = old.get(hunk.range.clone())?;
    let prefix: usize = was
        .chars()
        .zip(hunk.text.chars())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum();
    let (was, text) = (was.get(prefix..)?, hunk.text.get(prefix..)?);
    let suffix: usize = was
        .chars()
        .rev()
        .zip(text.chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum();
    Some(Hunk {
        range: hunk.range.start + prefix..hunk.range.end - suffix,
        text: text.get(..text.len() - suffix)?,
    })
}

/// Changed `(old tokens, new tokens)` index ranges.
fn changed_runs(a: &[&str], b: &[&str]) -> Option<Vec<(Range<usize>, Range<usize>)>> {
    if a.is_empty() || b.is_empty() {
        return Some(if a.is_empty() && b.is_empty() {
            Vec::new()
        } else {
            vec![(0..a.len(), 0..b.len())]
        });
    }
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = (a.len() + b.len()).min(MAX_DIFF_COST) as isize;
    if (n - m).abs() > max {
        // Not searchable within the bound.
        return None;
    }
    // `trace[d]` holds the furthest `x` on diagonals `-d, -d+2, …, d`.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let get = |row: &[isize], d: isize, k: isize| {
        usize::try_from((k + d) / 2)
            .ok()
            .and_then(|i| row.get(i).copied())
            .unwrap_or(0)
    };
    let down = |row: &[isize], d: isize, k: isize| {
        k == -d || (k != d && get(row, d - 1, k - 1) < get(row, d - 1, k + 1))
    };
    let mut found = None;
    'search: for d in 0..=max {
        let previous = trace.last().map(Vec::as_slice).unwrap_or_default();
        let mut row = Vec::with_capacity(d as usize + 1);
        for k in (-d..=d).step_by(2) {
            let mut x = if d == 0 {
                0
            } else if down(previous, d, k) {
                get(previous, d - 1, k + 1)
            } else {
                get(previous, d - 1, k - 1) + 1
            };
            while x < n && x - k < m && a.get(x as usize) == b.get((x - k) as usize) {
                x += 1;
            }
            row.push(x);
            if x >= n && x - k >= m {
                trace.push(row);
                found = Some(d);
                break 'search;
            }
        }
        trace.push(row);
    }

    let mut runs: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..=found?).rev() {
        let previous = trace.get(d as usize - 1)?;
        let k = x - y;
        let inserted = down(previous, d, k);
        let from_k = if inserted { k + 1 } else { k - 1 };
        let from_x = get(previous, d - 1, from_k);
        let from_y = from_x - from_k;
        let (step_x, step_y) = if inserted {
            (from_x, from_y + 1)
        } else {
            (from_x + 1, from_y)
        };
        let old_run = from_x as usize..step_x as usize;
        let new_run = from_y as usize..step_y as usize;
        match runs.last_mut() {
            // Joined with the following change when no equal token lies between them.
            Some((old, new)) if old.start == old_run.end && new.start == new_run.end => {
                old.start = old_run.start;
                new.start = new_run.start;
            }
            _ => runs.push((old_run, new_run)),
        }
        (x, y) = (from_x, from_y);
    }
    runs.reverse();
    Some(runs)
}

/// Line-by-line diff for large rewrites that keep the number of lines, such as a translation.
fn diff_by_line<'a>(old: &str, new: &'a str) -> Option<Vec<Hunk<'a>>> {
    if old.split('\n').count() != new.split('\n').count() {
        return None;
    }
    let mut at = 0usize;
    let mut hunks = Vec::new();
    for (was, now) in old.split('\n').zip(new.split('\n')) {
        hunks.extend(diff(was, now)?.into_iter().map(|h| Hunk {
            range: h.range.start + at..h.range.end + at,
            text: h.text,
        }));
        at += was.len() + 1;
    }
    Some(hunks)
}
