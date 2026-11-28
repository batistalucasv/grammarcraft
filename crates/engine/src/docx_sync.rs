use std::sync::Arc;

use craft_wordmodel::{
    Block, Blocks, CharProps, Document as WordDoc, ParaProps, Paragraph, Path, StoryRef, Table,
    para, para_block,
};

/// Synchronize a byte-span replacement from `before_text` (`start..end` -> `replacement`)
/// directly into `word_doc` while preserving paragraph properties, untouched run
/// formatting, styles, numbering, parts (headers/footers/notes), and media.
pub(crate) fn sync_span_replace(
    word_doc: &mut WordDoc,
    before_text: &str,
    start: usize,
    end: usize,
    replacement: &str,
) {
    if !replacement.contains('\n')
        && start <= end
        && end <= before_text.len()
        && before_text
            .get(start..end)
            .is_some_and(|slice| !slice.contains('\n'))
        && try_sync_single_para_span(word_doc, before_text, start, end, replacement)
    {
        return;
    }

    let (Some(prefix), Some(suffix)) = (before_text.get(..start), before_text.get(end..)) else {
        return;
    };
    let after_cap = before_text
        .len()
        .saturating_sub(end.saturating_sub(start))
        .saturating_add(replacement.len());
    let mut after = String::with_capacity(after_cap);
    after.push_str(prefix);
    after.push_str(replacement);
    after.push_str(suffix);
    sync_full_text(word_doc, &after);
}

/// Synchronize a full plain-text document replacement (`doc.set_text`,
/// `ai.applyResult`, or multi-paragraph edits) into `word_doc` while preserving
/// unchanged blocks, inline formatting on untouched substrings, and package parts.
pub(crate) fn sync_full_text(word_doc: &mut WordDoc, new_text: &str) {
    let normalized_lines: Vec<String> = new_text
        .split('\n')
        .map(|line| line.trim_end_matches('\r').to_owned())
        .collect();
    let new_lines: Vec<&str> = normalized_lines.iter().map(String::as_str).collect();

    if word_doc
        .body
        .iter()
        .all(|block| matches!(&**block, Block::Para(_)))
    {
        sync_all_para_body(word_doc, &new_lines);
        return;
    }

    sync_mixed_body(word_doc, &new_lines);
}

fn try_sync_single_para_span(
    word_doc: &mut WordDoc,
    before_text: &str,
    start: usize,
    end: usize,
    replacement: &str,
) -> bool {
    let Some((path, local_start, local_end, expected_plain)) =
        locate_para_span(&word_doc.body, start, end)
    else {
        return false;
    };
    let span_start = start.saturating_sub(local_start);
    let span_end = span_start.saturating_add(expected_plain.len());
    if before_text.get(span_start..span_end) != Some(expected_plain.as_str()) {
        return false;
    }

    let Ok(target) = word_doc.para_mut(StoryRef::Body, &path) else {
        return false;
    };
    apply_para_plain_edit(target, local_start, local_end, replacement);
    true
}

fn locate_para_span(
    blocks: &Blocks,
    start: usize,
    end: usize,
) -> Option<(Path, usize, usize, String)> {
    let mut cursor = 0usize;
    for (block_idx, block) in blocks.iter().enumerate() {
        match &**block {
            Block::Para(p) => {
                let plain = p.plain_text();
                let block_end = cursor.saturating_add(plain.len());
                if start >= cursor && end <= block_end {
                    return Some((
                        Path::top(block_idx),
                        start.saturating_sub(cursor),
                        end.saturating_sub(cursor),
                        plain,
                    ));
                }
                if cursor > end {
                    return None;
                }
                cursor = block_end.saturating_add(1);
            }
            Block::Table(table) => {
                if let Some(found) =
                    locate_table_para_span(table, block_idx, &mut cursor, start, end)
                {
                    return Some(found);
                }
                if cursor > end {
                    return None;
                }
            }
        }
    }
    None
}

fn locate_table_para_span(
    table: &Table,
    block_idx: usize,
    cursor: &mut usize,
    start: usize,
    end: usize,
) -> Option<(Path, usize, usize, String)> {
    for (row_idx, row) in table.rows.iter().enumerate() {
        for (cell_idx, cell) in row.cells.iter().enumerate() {
            if cell_idx > 0 {
                *cursor = cursor.saturating_add(1); // `\t`
            }
            if let Some(found) = locate_cell_para_span(
                &cell.blocks,
                [block_idx, row_idx, cell_idx],
                cursor,
                start,
                end,
            ) {
                return Some(found);
            }
        }
        *cursor = cursor.saturating_add(1); // `\n`
    }
    None
}

fn locate_cell_para_span(
    cell_blocks: &Blocks,
    prefix: [usize; 3],
    cursor: &mut usize,
    start: usize,
    end: usize,
) -> Option<(Path, usize, usize, String)> {
    for (inner_idx, inner) in cell_blocks.iter().enumerate() {
        if inner_idx > 0 {
            *cursor = cursor.saturating_add(1); // `' '` between cell blocks
        }
        let Block::Para(p) = &**inner else {
            // Skip nested-table offsets conservatively via full-text fallback.
            return None;
        };
        let plain = p.plain_text();
        let para_end = cursor.saturating_add(plain.len());
        if start >= *cursor && end <= para_end {
            let path = Path(vec![
                prefix[0] as u32,
                prefix[1] as u32,
                prefix[2] as u32,
                inner_idx as u32,
            ]);
            return Some((
                path,
                start.saturating_sub(*cursor),
                end.saturating_sub(*cursor),
                plain,
            ));
        }
        *cursor = para_end;
    }
    None
}

fn sync_all_para_body(word_doc: &mut WordDoc, new_lines: &[&str]) {
    let old_plains: Vec<String> = word_doc
        .body
        .iter()
        .filter_map(|block| match &**block {
            Block::Para(p) => Some(p.plain_text()),
            Block::Table(_) => None,
        })
        .collect();
    let old_len = old_plains.len();
    let new_len = new_lines.len();

    let mut prefix = 0usize;
    while prefix < old_len && prefix < new_len && old_plains[prefix] == new_lines[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix < old_len.saturating_sub(prefix)
        && suffix < new_len.saturating_sub(prefix)
        && old_plains[old_len - 1 - suffix] == new_lines[new_len - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid_end = old_len.saturating_sub(suffix);
    let new_mid_end = new_len.saturating_sub(suffix);
    sync_middle_para_range(
        word_doc,
        prefix,
        old_mid_end,
        &new_lines[prefix..new_mid_end],
    );
}

fn sync_mixed_body(word_doc: &mut WordDoc, new_lines: &[&str]) {
    let block_lines: Vec<Vec<String>> = word_doc
        .body
        .iter()
        .map(|block| render_block_lines(block))
        .collect();
    let old_block_count = block_lines.len();

    let mut prefix_blocks = 0usize;
    let mut prefix_lines = 0usize;
    while prefix_blocks < old_block_count {
        let lines = &block_lines[prefix_blocks];
        let Some(target) = new_lines.get(prefix_lines..prefix_lines + lines.len()) else {
            break;
        };
        if !lines_match(lines, target) {
            break;
        }
        prefix_blocks += 1;
        prefix_lines += lines.len();
    }

    let mut suffix_blocks = 0usize;
    let mut suffix_lines = 0usize;
    while suffix_blocks < old_block_count.saturating_sub(prefix_blocks) {
        let lines = &block_lines[old_block_count - 1 - suffix_blocks];
        let avail = new_lines.len().saturating_sub(prefix_lines + suffix_lines);
        if lines.len() > avail {
            break;
        }
        let start = new_lines.len() - suffix_lines - lines.len();
        let end = new_lines.len() - suffix_lines;
        if !lines_match(lines, &new_lines[start..end]) {
            break;
        }
        suffix_blocks += 1;
        suffix_lines += lines.len();
    }

    let mid_block_end = old_block_count.saturating_sub(suffix_blocks);
    let mid_line_end = new_lines.len().saturating_sub(suffix_lines);
    let mid_slice = &new_lines[prefix_lines..mid_line_end];

    let mid_all_paras = word_doc
        .body
        .get(prefix_blocks..mid_block_end)
        .is_some_and(|slice| slice.iter().all(|b| matches!(&**b, Block::Para(_))));

    if mid_all_paras {
        sync_middle_para_range(word_doc, prefix_blocks, mid_block_end, mid_slice);
        return;
    }

    let (template_mark, template_props) =
        adjacent_para_style(&word_doc.body, prefix_blocks, mid_block_end);
    let mut replacements: Vec<Arc<Block>> = Vec::with_capacity(mid_slice.len().max(1));
    for line in mid_slice {
        replacements.push(para_block(build_para_from_template(
            line,
            &template_mark,
            &template_props,
        )));
    }
    word_doc
        .body
        .splice(prefix_blocks..mid_block_end, replacements);
    word_doc.ensure_nonempty();
}

fn sync_middle_para_range(
    word_doc: &mut WordDoc,
    mid_start: usize,
    mid_end: usize,
    mid_lines: &[&str],
) {
    let old_mid_len = mid_end.saturating_sub(mid_start);
    let new_mid_len = mid_lines.len();
    let paired = old_mid_len.min(new_mid_len);

    for (offset, target_line) in mid_lines.iter().take(paired).enumerate() {
        let idx = mid_start.saturating_add(offset);
        if let Ok(para) = word_doc.para_mut(StoryRef::Body, &Path::top(idx)) {
            replace_para_text_diff(para, target_line);
        }
    }

    if new_mid_len > old_mid_len {
        let (template_mark, template_props) =
            adjacent_para_style(&word_doc.body, mid_start, mid_end);
        let extra: Vec<Arc<Block>> = mid_lines
            .iter()
            .skip(paired)
            .map(|line| {
                para_block(build_para_from_template(
                    line,
                    &template_mark,
                    &template_props,
                ))
            })
            .collect();
        let insert_at = mid_start.saturating_add(paired);
        word_doc.body.splice(insert_at..insert_at, extra);
    } else if old_mid_len > new_mid_len {
        let drain_start = mid_start.saturating_add(paired);
        let preserved_section = word_doc.body.get(drain_start..mid_end).and_then(|slice| {
            slice.iter().rev().find_map(|b| match &**b {
                Block::Para(p) => p.section.clone(),
                Block::Table(_) => None,
            })
        });
        word_doc.body.drain(drain_start..mid_end);
        word_doc.ensure_nonempty();
        if let Some(sect) = preserved_section {
            let attach_idx = drain_start.saturating_sub(1);
            if let Ok(para) = word_doc.para_mut(StoryRef::Body, &Path::top(attach_idx))
                && para.section.is_none()
            {
                para.section = Some(sect);
            }
        }
    }
}

fn adjacent_para_style(body: &Blocks, start: usize, end: usize) -> (CharProps, ParaProps) {
    let candidate = end
        .checked_sub(1)
        .filter(|idx| *idx >= start)
        .and_then(|idx| body.get(idx))
        .or_else(|| start.checked_sub(1).and_then(|idx| body.get(idx)))
        .or_else(|| body.get(end))
        .and_then(|block| match &**block {
            Block::Para(p) => Some(p),
            Block::Table(_) => None,
        });
    let Some(para) = candidate else {
        return (CharProps::default(), ParaProps::default());
    };
    let mut props = para.props.clone();
    // Avoid cloning a heading style onto newly added trailing paragraphs.
    if props
        .style
        .as_deref()
        .is_some_and(|s| s.starts_with("Heading"))
    {
        props.style = None;
    }
    (para.mark.clone(), props)
}

fn build_para_from_template(text: &str, mark: &CharProps, props: &ParaProps) -> Paragraph {
    let mut para = Paragraph::with_text(text, mark.clone());
    para.props = props.clone();
    para
}

fn render_block_lines(block: &Block) -> Vec<String> {
    match block {
        Block::Para(p) => vec![p.plain_text()],
        Block::Table(table) => {
            let mut tmp = WordDoc::new();
            tmp.body = vec![Arc::new(Block::Table(table.clone()))];
            let rendered = tmp.plain_text(StoryRef::Body);
            if rendered.is_empty() && table.rows.is_empty() {
                Vec::new()
            } else {
                rendered.split('\n').map(str::to_owned).collect()
            }
        }
    }
}

fn lines_match(a: &[String], b: &[&str]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(left, right)| left == right)
}

fn replace_para_text_diff(para: &mut Paragraph, target_plain: &str) {
    let old_plain = para.plain_text();
    if old_plain == target_plain {
        return;
    }
    let prefix_bytes = common_utf8_prefix_len(&old_plain, target_plain);
    let old_rest = old_plain.get(prefix_bytes..).unwrap_or("");
    let new_rest = target_plain.get(prefix_bytes..).unwrap_or("");
    let suffix_bytes = common_utf8_suffix_len(old_rest, new_rest);

    let plain_del_start = prefix_bytes;
    let plain_del_end = old_plain.len().saturating_sub(suffix_bytes);
    let new_ins_end = target_plain.len().saturating_sub(suffix_bytes);
    let replacement = target_plain.get(prefix_bytes..new_ins_end).unwrap_or("");

    apply_para_plain_edit(para, plain_del_start, plain_del_end, replacement);
}

fn apply_para_plain_edit(
    para: &mut Paragraph,
    plain_start: usize,
    plain_end: usize,
    replacement: &str,
) {
    let (raw_start, raw_end) = plain_to_raw_offsets(para, plain_start, plain_end);
    let props = if raw_start < raw_end {
        para.props_of_char(raw_start).clone()
    } else {
        para.props_at(raw_start).clone()
    };
    let _ = para.delete(raw_start, raw_end);
    if !replacement.is_empty() {
        let _ = para.insert_text(raw_start, replacement, &props);
    }
    para.normalize();
}

fn plain_to_raw_offsets(para: &Paragraph, plain_start: usize, plain_end: usize) -> (usize, usize) {
    let mut plain_pos = 0usize;
    let mut raw_start = None;
    let mut raw_end = None;
    let mut obj_idx = 0usize;

    for (raw_idx, ch) in para.text.char_indices() {
        if raw_start.is_none() && plain_pos >= plain_start {
            raw_start = Some(raw_idx);
        }
        if raw_end.is_none() && plain_pos >= plain_end {
            raw_end = Some(raw_idx);
            break;
        }
        if ch == para::OBJ {
            let obj_len = para
                .objects
                .get(obj_idx)
                .map_or(0, |obj| obj.plain_text().len());
            plain_pos = plain_pos.saturating_add(obj_len);
            obj_idx = obj_idx.saturating_add(1);
        } else {
            plain_pos = plain_pos.saturating_add(ch.len_utf8());
        }
    }

    let total_raw = para.text.len();
    let start = raw_start.unwrap_or(total_raw);
    let end = raw_end.unwrap_or(total_raw).max(start);
    (start, end)
}

fn common_utf8_prefix_len(a: &str, b: &str) -> usize {
    let mut len = 0usize;
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca != cb {
            break;
        }
        len = len.saturating_add(ca.len_utf8());
    }
    len
}

fn common_utf8_suffix_len(a: &str, b: &str) -> usize {
    let mut len = 0usize;
    for (ca, cb) in a.chars().rev().zip(b.chars().rev()) {
        if ca != cb {
            break;
        }
        len = len.saturating_add(ca.len_utf8());
    }
    len
}
