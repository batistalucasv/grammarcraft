//! Translation lookup for every user-visible string.
//!
//! English is the key (house rule 16): `tr("Open")` returns the translation for the active
//! language, or `"Open"` itself when there is none. Translations live in storytold/craft-i18n; this
//! app embeds no catalogs yet, so every lookup currently returns the English source. The template
//! `locales/en/grammarcraft.tsv` lists every key and is kept in sync with the call sites by the
//! `catalog_template_matches_call_sites` test below.

use std::sync::OnceLock;

use craft::i18n::{Embedded, I18n, Lang, fmt};

/// Catalogs embedded at build time: (locale, shared catalog, this app's catalog). None yet.
static EMBEDDED: &Embedded = &[];

fn catalog() -> &'static (I18n, Lang) {
    static CATALOG: OnceLock<(I18n, Lang)> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let (i18n, problems) = I18n::new(EMBEDDED, &[]);
        for problem in problems {
            eprintln!("warning: translation catalog: {problem}");
        }
        let lang = i18n.system_lang();
        (i18n, lang)
    })
}

/// `source` in the active language, or `source` itself when it has no translation.
pub(crate) fn tr(source: &'static str) -> &'static str {
    let (i18n, lang) = catalog();
    i18n.t(*lang, source)
}

/// [`tr`] of `template`, with each `{name}` filled from `args`.
pub(crate) fn tr_fmt(template: &'static str, args: &[(&str, &str)]) -> String {
    fmt(tr(template), args)
}

/// A counted string: `one` when `n` is 1 and `other` otherwise (as the language's plural rules
/// choose), with `{n}` written as the region writes numbers. Both forms are English source text.
pub(crate) fn trn(n: usize, one: &'static str, other: &'static str) -> String {
    let (i18n, lang) = catalog();
    i18n.trn(*lang, u64::try_from(n).unwrap_or(u64::MAX), one, other)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use craft::i18n::catalog;

    use super::*;

    /// The string literal that opens at `rest` (just after the opening quote), unescaped.
    fn literal(rest: &str) -> Option<String> {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None
    }

    /// Keys the sources look up: (`@plural` or empty context, source text).
    fn call_site_keys() -> BTreeSet<(&'static str, String)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut keys = BTreeSet::new();
        for entry in std::fs::read_dir(&dir).expect("read src dir") {
            let path = entry.expect("dir entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // This file's own docs and tests mention `tr("...")` as examples.
            if name == "tests.rs" || name == "i18n.rs" || !name.ends_with(".rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read source");
            for (prefix, plural) in [("tr(", false), ("tr_fmt(", false), ("trn(", true)] {
                let mut rest = text.as_str();
                while let Some(at) = rest.find(prefix) {
                    let before = rest[..at].chars().next_back();
                    rest = &rest[at + prefix.len()..];
                    // Skip longer names (`str(`, `entr(`) and the helper definitions.
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    if !plural {
                        // rustfmt may wrap the call, so the literal can start on the next line.
                        if let Some(key) = rest.trim_start().strip_prefix('"').and_then(literal) {
                            keys.insert(("", key));
                        }
                    } else {
                        // trn(count, "one", "other"): the two literals follow the count.
                        let mut forms = Vec::new();
                        let mut scan = rest;
                        while forms.len() < 2 {
                            let Some(q) = scan.find('"') else { break };
                            let Some(form) = literal(&scan[q + 1..]) else {
                                break;
                            };
                            scan = &scan[q + 1 + form.len() + 1..];
                            forms.push(form);
                        }
                        if let [one, other] = forms.as_slice() {
                            keys.insert(("@plural", format!("{one}|{other}")));
                        }
                    }
                }
            }
        }
        keys
    }

    #[test]
    fn catalog_template_matches_call_sites() {
        let tsv = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales/en/grammarcraft.tsv");
        let text = std::fs::read_to_string(tsv).expect("read English template");
        let (rows, problems) = catalog::parse(&text, 2);
        assert!(problems.is_empty(), "template has bad rows: {problems:?}");
        let listed: BTreeSet<(String, String)> =
            rows.into_iter().map(|r| (r.context, r.source)).collect();
        let used = call_site_keys();
        assert!(!used.is_empty(), "scanner found no call sites");
        let missing: Vec<_> = used
            .iter()
            .filter(|(c, s)| !listed.contains(&((*c).to_owned(), s.clone())))
            .collect();
        let stale: Vec<_> = listed
            .iter()
            .filter(|(c, s)| {
                !used.contains(&(if c == "@plural" { "@plural" } else { "" }, s.clone()))
            })
            .collect();
        assert!(
            missing.is_empty(),
            "keys used but not in the template: {missing:?}"
        );
        assert!(
            stale.is_empty(),
            "template keys no call site uses: {stale:?}"
        );
    }

    #[test]
    fn missing_translation_is_english() {
        assert_eq!(tr("No such key, anywhere"), "No such key, anywhere");
        assert_eq!(tr_fmt("Hi {who}", &[("who", "you")]), "Hi you");
        assert_eq!(trn(1, "{n} cat", "{n} cats"), "1 cat");
        assert_eq!(trn(3, "{n} cat", "{n} cats"), "3 cats");
    }
}
