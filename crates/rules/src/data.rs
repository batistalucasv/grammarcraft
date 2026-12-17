//! Plain-text rule data embedded at compile time and parsed once at first use.
//!
//! Files live in `crates/rules/data/`. Format: UTF-8, one entry per line,
//! columns separated by a single TAB. Blank lines and lines starting with `#`
//! are ignored. A line with the wrong column count, an empty column or a
//! column with leading/trailing whitespace is malformed: it is skipped at run
//! time (never a panic) and counted so the unit test below can reject it.

pub(crate) const PT_BR_SUGGEST_SRC: &str = include_str!("../data/pt_br_suggest.txt");
pub(crate) const PT_BR_KNOWN_SRC: &str = include_str!("../data/pt_br_known.txt");
pub(crate) const EN_SYMSPELL_SRC: &str = include_str!("../data/en_symspell_words.txt");
pub(crate) const PT_TYPOS_SRC: &str = include_str!("../data/typos_pt.tsv");
pub(crate) const EN_TYPOS_SRC: &str = include_str!("../data/typos_en.tsv");
pub(crate) const ES_TYPOS_SRC: &str = include_str!("../data/typos_es.tsv");
pub(crate) const EN_CONTEXTUAL_SRC: &str = include_str!("../data/contextual_en.tsv");
pub(crate) const PT_BR_CONTEXTUAL_SRC: &str = include_str!("../data/contextual_pt_br.tsv");
pub(crate) const ES_CONTEXTUAL_SRC: &str = include_str!("../data/contextual_es.tsv");

/// Rows of `N` TAB-separated columns plus the number of malformed lines skipped.
pub(crate) type Rows<const N: usize> = (Vec<[&'static str; N]>, usize);

pub(crate) fn parse_rows<const N: usize>(src: &'static str) -> Rows<N> {
    let mut rows = Vec::new();
    let mut malformed = 0usize;
    for line in src.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut row = [""; N];
        let mut parts = line.split('\t');
        let mut ok = true;
        for slot in &mut row {
            match parts.next() {
                Some(col) if !col.is_empty() && col == col.trim() => *slot = col,
                _ => ok = false,
            }
        }
        if ok && parts.next().is_none() {
            rows.push(row);
        } else {
            malformed += 1;
        }
    }
    (rows, malformed)
}

/// One word per line.
pub(crate) fn parse_words(src: &'static str) -> Vec<&'static str> {
    parse_rows::<1>(src).0.into_iter().map(|[w]| w).collect()
}

/// Two-column `key<TAB>value` pairs.
pub(crate) fn parse_pairs(src: &'static str) -> Vec<(&'static str, &'static str)> {
    parse_rows::<2>(src)
        .0
        .into_iter()
        .map(|[a, b]| (a, b))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_data_file_parses_without_malformed_lines() {
        for (name, src, cols) in [
            ("pt_br_suggest", PT_BR_SUGGEST_SRC, 1),
            ("pt_br_known", PT_BR_KNOWN_SRC, 1),
            ("en_symspell_words", EN_SYMSPELL_SRC, 1),
            ("typos_pt", PT_TYPOS_SRC, 2),
            ("typos_en", EN_TYPOS_SRC, 2),
            ("typos_es", ES_TYPOS_SRC, 2),
            ("contextual_en", EN_CONTEXTUAL_SRC, 5),
            ("contextual_pt_br", PT_BR_CONTEXTUAL_SRC, 5),
            ("contextual_es", ES_CONTEXTUAL_SRC, 5),
        ] {
            let (len, malformed) = match cols {
                1 => {
                    let r = parse_rows::<1>(src);
                    (r.0.len(), r.1)
                }
                2 => {
                    let r = parse_rows::<2>(src);
                    (r.0.len(), r.1)
                }
                _ => {
                    let r = parse_rows::<5>(src);
                    (r.0.len(), r.1)
                }
            };
            assert_eq!(malformed, 0, "{name} has malformed lines");
            assert!(len > 0, "{name} is empty");
        }
    }

    #[test]
    fn parser_flags_bad_lines_instead_of_panicking() {
        let r = parse_rows::<2>("# c\n\na\tb\nonly\nx\t\ny\tz\textra\n a\tb\nok\tfine\n");
        assert_eq!(r.0, vec![["a", "b"], ["ok", "fine"]]);
        assert_eq!(r.1, 4);
    }
}
