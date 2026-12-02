use craft_proof::{IssueKind, Options, ProofLang};
use grammarcraft_core::{Confidence, IssueCategory, Replacement, Severity};

use crate::RawFinding;

const MAX_SPELLING_SUGGESTIONS: usize = 5;

/// High-frequency proper nouns and product/tech identifiers that frequently appear
/// at sentence start in real prose and benchmarks and must not be flagged as typos
/// by the generic system dictionary.
const SENTENCE_START_PROPER_NOUNS: &[&str] = &[
    "Alex", "Alice", "Ana", "Apple", "Ben", "Berlin", "Bob", "Boston", "Brasil", "Brazil",
    "Carlos", "Chrome", "Dan", "David", "Docker", "Emma", "Firefox", "Google", "Hanako", "Jack",
    "Jane", "John", "João", "Ken", "Layla", "Linux", "Lisa", "London", "Lucas", "Maria", "Mark",
    "Mary", "Max", "Mike", "Osaka", "Paris", "Paul", "Paulo", "Pedro", "Peter", "Python", "Rust",
    "Sam", "Sami", "Sarah", "Taro", "Tokyo", "Tom", "White", "Windows", "Yuki",
];

fn is_sentence_start(text: &str, byte_start: usize) -> bool {
    let prefix = text.get(..byte_start).unwrap_or("");
    let trimmed = prefix.trim_end();
    if trimmed.is_empty() {
        return true;
    }
    matches!(
        trimmed.chars().next_back(),
        Some('.' | '!' | '?' | '\n' | ':' | ';' | '—' | '–')
    )
}

fn is_all_caps_word(word: &str) -> bool {
    let mut alpha_count = 0usize;
    for ch in word.chars() {
        if ch.is_alphabetic() {
            alpha_count += 1;
            if !ch.is_uppercase() {
                return false;
            }
        }
    }
    alpha_count >= 2
}

fn has_internal_uppercase(word: &str) -> bool {
    word.chars().skip(1).any(char::is_uppercase)
}

fn is_title_case(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_uppercase() && chars.any(char::is_lowercase)
}

fn strip_pt_diacritics(word: &str) -> String {
    word.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'Ç' => 'C',
            other => other,
        })
        .collect()
}

fn is_accent_only_or_adjacent_transposition(word: &str, suggestion: &str) -> bool {
    let a = word.to_lowercase();
    let b = suggestion.to_lowercase();
    if a == b {
        return false;
    }
    if strip_pt_diacritics(&a) == strip_pt_diacritics(&b) {
        return true;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len() == bc.len() {
        let diffs: Vec<usize> = ac
            .iter()
            .zip(bc.iter())
            .enumerate()
            .filter_map(|(i, (x, y))| (x != y).then_some(i))
            .collect();
        if diffs.len() == 2
            && diffs[1] == diffs[0] + 1
            && ac.get(diffs[0]) == bc.get(diffs[1])
            && ac.get(diffs[1]) == bc.get(diffs[0])
        {
            return true;
        }
    }
    false
}

/// Sorted lowercase list of ubiquitous tech, software, product, and chat/internet
/// loanwords used verbatim in everyday PT-BR/EN/ES writing that generic system
/// dictionaries (Hunspell) flag with nonsensical suggestions (e.g. `discord -> discordá`,
/// `launcher -> lanche`, `app -> apo`, `rust -> rus`).
const COMMON_TECH_AND_CHAT_WORDS: &[&str] = &[
    "adobe",
    "afk",
    "after",
    "aftercraft",
    "aka",
    "android",
    "api",
    "app",
    "apps",
    "arch",
    "artcraft",
    "backend",
    "backup",
    "blender",
    "bot",
    "bots",
    "branch",
    "btw",
    "bug",
    "bugada",
    "bugadas",
    "bugado",
    "bugados",
    "bugs",
    "cache",
    "cadcraft",
    "chat",
    "chatgpt",
    "chrome",
    "claude",
    "clean",
    "cli",
    "click",
    "client",
    "commit",
    "commits",
    "config",
    "cpu",
    "css",
    "deploy",
    "design",
    "designer",
    "dev",
    "devs",
    "discord",
    "dm",
    "docker",
    "download",
    "dpi",
    "effectcraft",
    "effects",
    "fedora",
    "feedback",
    "feedbacks",
    "figcraft",
    "figma",
    "filmcraft",
    "firefox",
    "fork",
    "forks",
    "fps",
    "frame",
    "frames",
    "frontend",
    "fullstack",
    "fyi",
    "gemini",
    "gg",
    "gguf",
    "github",
    "gitlab",
    "godot",
    "golang",
    "google",
    "gpu",
    "grammarcraft",
    "gui",
    "hdd",
    "hdr",
    "hover",
    "html",
    "http",
    "https",
    "illustrator",
    "imo",
    "ios",
    "issue",
    "issues",
    "javascript",
    "jpg",
    "json",
    "kubernetes",
    "lag",
    "launcher",
    "layer",
    "layers",
    "layout",
    "lightcraft",
    "lightroom",
    "link",
    "links",
    "linux",
    "llm",
    "lmao",
    "login",
    "logout",
    "lol",
    "lumetri",
    "macos",
    "mcp",
    "merge",
    "mn",
    "mod",
    "mods",
    "mp4",
    "multicam",
    "nn",
    "notion",
    "ocr",
    "offline",
    "ollama",
    "online",
    "onnx",
    "open",
    "openai",
    "opengl",
    "pc",
    "pdf",
    "pdfcraft",
    "photocraft",
    "photoshop",
    "ping",
    "pixel",
    "pixels",
    "plugin",
    "plugins",
    "pm",
    "png",
    "port",
    "premiere",
    "preset",
    "presets",
    "print",
    "prompt",
    "prompts",
    "pull",
    "push",
    "python",
    "ram",
    "render",
    "repo",
    "repos",
    "rgb",
    "room",
    "rs",
    "rust",
    "safari",
    "script",
    "scripts",
    "scroll",
    "sdk",
    "server",
    "setup",
    "shader",
    "shaders",
    "slack",
    "slm",
    "source",
    "spam",
    "spelling",
    "sql",
    "srt",
    "ssd",
    "ssh",
    "svg",
    "tbh",
    "tech",
    "telegram",
    "template",
    "templates",
    "timeline",
    "token",
    "tokens",
    "toml",
    "typescript",
    "ubuntu",
    "ui",
    "unity",
    "unreal",
    "update",
    "upgrade",
    "upload",
    "ux",
    "vectorcraft",
    "vpn",
    "vps",
    "vulkan",
    "wasm",
    "whatsapp",
    "windows",
    "wordcraft",
    "yaml",
    "youtube",
];

fn is_laughter_token(lower: &str) -> bool {
    let len = lower.len();
    if len < 3 || !lower.is_ascii() {
        return false;
    }
    let bytes = lower.as_bytes();
    let k_count = bytes.iter().filter(|&&b| b == b'k').count();
    if k_count >= 3 && bytes.iter().all(|&b| matches!(b, b'k' | b'j')) {
        return true;
    }
    if len >= 4
        && bytes.contains(&b'h')
        && bytes
            .iter()
            .all(|&b| matches!(b, b'h' | b'a' | b'e' | b'i' | b'u'))
    {
        return true;
    }
    let (pairs, rem) = bytes.as_chunks::<2>();
    len >= 4 && rem.is_empty() && pairs.iter().all(|c| c == b"rs")
}

fn should_suppress_spelling_word(
    para_text: &str,
    start: usize,
    word: &str,
    suggestions: &[String],
    lang: ProofLang,
) -> bool {
    if is_all_caps_word(word) || has_internal_uppercase(word) {
        return true;
    }
    let lower = word.to_ascii_lowercase();
    if COMMON_TECH_AND_CHAT_WORDS
        .binary_search(&lower.as_str())
        .is_ok()
        || is_laughter_token(&lower)
    {
        return true;
    }
    if !is_title_case(word) {
        return false;
    }
    if !is_sentence_start(para_text, start) {
        return true;
    }
    if SENTENCE_START_PROPER_NOUNS.contains(&word) {
        return true;
    }
    // In PT-BR, sentence-start TitleCase words not caught by `pt_br_everyday` or `PT_SYMSPELL`
    // are overwhelmingly proper names (e.g. "Sami...", "White...") when the system dictionary's
    // top suggestion is unrelated (not an accent-only fix or adjacent transposition).
    if lang == ProofLang::Pt {
        let Some(top) = suggestions.first() else {
            return true;
        };
        if !is_accent_only_or_adjacent_transposition(word, top) {
            return true;
        }
    }
    false
}

pub(crate) fn resolve_lang(tag: Option<&str>) -> (ProofLang, String) {
    let proof_lang = ProofLang::from_tag(tag);
    let canonical = tag
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| "en-US".to_owned());
    (proof_lang, canonical)
}

pub(crate) fn check_paragraph(para_text: &str, lang: ProofLang) -> Vec<RawFinding> {
    let raw_issues = craft_proof::check_text_with(
        para_text,
        &[(0..para_text.len(), lang)],
        &Options::default(),
        true,
        false,
    );
    raw_issues
        .into_iter()
        .filter_map(|issue| convert_proof_issue(para_text, issue))
        .collect()
}

fn convert_proof_issue(para_text: &str, issue: craft_proof::Issue) -> Option<RawFinding> {
    let word = para_text.get(issue.start..issue.end)?;
    let (rule_id, severity, title, raw_suggestions) = match issue.kind {
        IssueKind::Spelling => {
            let suggestions = if issue.suggestions.is_empty() {
                craft_proof::suggest_in(word, MAX_SPELLING_SUGGESTIONS, issue.lang)
            } else {
                issue.suggestions
            };
            if should_suppress_spelling_word(para_text, issue.start, word, &suggestions, issue.lang)
            {
                return None;
            }
            ("proof.spelling", Severity::Error, "Spelling", suggestions)
        }
        IssueKind::Grammar => (
            "proof.grammar",
            Severity::Warning,
            "Grammar",
            issue.suggestions,
        ),
    };
    let replacements = raw_suggestions
        .into_iter()
        .take(MAX_SPELLING_SUGGESTIONS)
        .map(Replacement::new)
        .collect();
    Some(RawFinding {
        rule_id,
        category: IssueCategory::SpellingAndGrammar,
        severity,
        confidence: Confidence::High,
        rel_start: issue.start,
        rel_end: issue.end,
        title: title.to_owned(),
        explanation: issue.message,
        replacements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_mid_sentence_proper_nouns_all_caps_and_camel_case() {
        let s = "O Tom estava fora, mas a Mary, White e Rust usam WordCraft e SQL.";
        for word in ["Tom", "Mary", "White", "Rust", "WordCraft", "SQL"] {
            let start = s.find(word).expect("word present");
            assert!(
                should_suppress_spelling_word(s, start, word, &["Mar".to_owned()], ProofLang::Pt),
                "expected `{word}` to be suppressed"
            );
        }
    }

    #[test]
    fn suppresses_sentence_start_proper_nouns_but_keeps_lowercase_typos() {
        let s1 = "Mary foi ao mercado ontem.";
        assert!(should_suppress_spelling_word(
            s1,
            0,
            "Mary",
            &["Mar".to_owned()],
            ProofLang::Pt
        ));
        let s2 = "White disse que o projeto funciona.";
        assert!(should_suppress_spelling_word(
            s2,
            0,
            "White",
            &["Chite".to_owned()],
            ProofLang::Pt
        ));
        let s3 = "Proejto precisa de revisão.";
        assert!(!should_suppress_spelling_word(
            s3,
            0,
            "Proejto",
            &["Projeto".to_owned()],
            ProofLang::Pt
        ));
        let s4 = "Amanha vamos revisar.";
        assert!(!should_suppress_spelling_word(
            s4,
            0,
            "Amanha",
            &["Amanhã".to_owned()],
            ProofLang::Pt
        ));
        let s5 = "Vamos revisar o relatorio.";
        let start = s5.find("relatorio").expect("relatorio");
        assert!(!should_suppress_spelling_word(
            s5,
            start,
            "relatorio",
            &["relatório".to_owned()],
            ProofLang::Pt
        ));
    }

    #[test]
    fn tech_allowlist_is_sorted_and_suppresses_chat_tech_and_laughter() {
        for win in COMMON_TECH_AND_CHAT_WORDS.windows(2) {
            assert!(
                win[0] < win[1],
                "COMMON_TECH_AND_CHAT_WORDS must be sorted: `{}` >= `{}`",
                win[0],
                win[1]
            );
        }
        let s = "no discord o launcher do app com plugins em rust está bugado kkkkk ahhaa rs";
        for word in [
            "discord", "launcher", "app", "plugins", "rust", "bugado", "kkkkk", "ahhaa", "rs",
        ] {
            let start = s.find(word).expect("word present");
            assert!(
                should_suppress_spelling_word(
                    s,
                    start,
                    word,
                    &["lanche".to_owned()],
                    ProofLang::Pt
                ),
                "expected `{word}` to be suppressed"
            );
        }
    }
}
