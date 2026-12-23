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
    fn new(word_doc: &WordDoc) -> Result<Self, CmdError> {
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
        if map.text != word_doc.plain_text(StoryRef::Body) {
            return Err(refuse("its text cannot be mapped to its paragraphs"));
        }
        Ok(map)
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
    let map = TextMap::new(word_doc)?;
    if map.text != before {
        return Err(refuse("the editor text and the document differ"));
    }
    // Last first, so the offsets of the hunks still to come stay valid.
    for hunk in hunks.iter().rev() {
        apply_hunk(word_doc, &map, before, hunk)?;
    }
    if word_doc.plain_text(StoryRef::Body) != after {
        return Err(refuse("the result would not match the editor text"));
    }
    Ok(())
}

fn apply_hunk(
    word_doc: &mut WordDoc,
    map: &TextMap,
    before: &str,
    hunk: &Hunk<'_>,
) -> Result<(), CmdError> {
    let Range { start, end } = hunk.range;
    let old = before.get(start..end).unwrap_or_default();
    let within_one = |range: &Range<usize>| {
        map.at(range.start)
            .filter(|segment| range.end <= segment.end)
    };
    // A soft break may be deleted inside its paragraph; a typed line end starts a paragraph.
    if !hunk.text.contains('\n')
        && let Some(segment) = within_one(&hunk.range)
    {
        let local = start - segment.start..end - segment.start;
        let target = word_doc
            .para_mut(StoryRef::Body, &segment.path)
            .map_err(|_| refuse("a paragraph is missing"))?;
        return edit_para(target, local, hunk.text);
    }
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

/// The raw byte range of a paragraph standing for the plain range `range`. Zero-width objects at
/// either edge stay outside it.
fn raw_range(p: &Paragraph, range: Range<usize>) -> Result<Range<usize>, CmdError> {
    let Range { start, end } = range;
    let mut plain = 0usize;
    let mut raw_start = None;
    let mut raw_end = None;
    // End of the last visible character before `start`, for insertions.
    let mut after_previous = 0usize;
    let mut objects = p.objects.iter();
    for (raw, ch) in p.text.char_indices() {
        let (len, object) = if ch == para::OBJ {
            (objects.next().map_or(0, |o| o.plain_text().len()), true)
        } else {
            (ch.len_utf8(), false)
        };
        if len == 0 {
            continue;
        }
        let next = plain + len;
        let inside = |offset: usize| plain < offset && offset < next;
        if inside(start) || inside(end) || (object && plain < end && next > start) {
            return Err(refuse(
                "it changes the text of a field, equation or similar object",
            ));
        }
        let raw_next = raw + ch.len_utf8();
        if next == start {
            after_previous = raw_next;
        }
        if plain == start {
            raw_start = Some(raw);
        }
        if next == end {
            raw_end = Some(raw_next);
        }
        plain = next;
    }
    if start > end || end > plain {
        return Err(refuse("the edited range does not match the document"));
    }
    if start == end {
        return Ok(after_previous..after_previous);
    }
    match (raw_start, raw_end) {
        (Some(a), Some(b)) if a <= b => Ok(a..b),
        _ => Err(refuse("the edited range does not match the document")),
    }
}

/// Replaces the plain range of one paragraph; objects without text inside it stay.
fn edit_para(p: &mut Paragraph, local: Range<usize>, text: &str) -> Result<(), CmdError> {
    let raw = raw_range(p, local)?;
    let props = props_for(p, &raw);
    let keep: Vec<usize> = p
        .objects_with_offsets()
        .filter(|(at, object)| raw.contains(at) && object.plain_text().is_empty())
        .map(|(at, _)| at)
        .collect();
    let failed = |_| refuse("a paragraph could not be edited");
    p.delete_except(raw.start, raw.end, &keep).map_err(failed)?;
    p.insert_text(raw.start, text, &props).map_err(failed)?;
    p.normalize();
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
        let raw = raw_range(&head, start..end)?;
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
        let from = raw_range(&head, start..head_len)?;
        props = props_for(&head, &from);
        let removed = head.split_off(from.start).map_err(failed)?;
        survivors(&removed, &mut kept)?;
        for p in rest {
            survivors(&p, &mut kept)?;
        }
        let to = if end == 0 {
            0
        } else {
            raw_range(&last, 0..end)?.end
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
