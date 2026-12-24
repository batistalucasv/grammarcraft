use std::io::Read;
use std::path::Path;

use grammarcraft_core::{
    Document, MAX_CUSTOM_FILE_BYTES, MAX_DOCUMENT_BYTES, MAX_STYLE_RULES, PersonalDictionary,
    SnippetCatalog, StyleGuide, StyleRule, WritingGoals,
};
use grammarcraft_rules::validate_style_rule;
use serde::{Deserialize, Serialize};

use crate::{CmdError, Session, file_access};

/// Current version of the `.grammarcraft.json` document format.
pub const FORMAT_VERSION: u32 = 1;

// Saving checks its payload against these same limits: never write a file that
// cannot be opened again.

/// Maximum raw file bytes read from disk when opening a plain-text document.
const MAX_OPEN_FILE_BYTES: u64 = (MAX_DOCUMENT_BYTES as u64) * 2;

/// Maximum `.json` document size read from disk (16 MiB). Larger than plain
/// text because it also holds the dictionary, style rules and snippets.
const MAX_JSON_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum `.docx` package size read from disk (16 MiB).
const MAX_DOCX_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum JSON bytes accepted when importing or exporting a [`StyleGuide`] (2 MiB).
pub(crate) const MAX_STYLE_GUIDE_JSON_BYTES: usize = 2 * 1024 * 1024;

/// Maximum local corpus files read in one `similarity.check` invocation.
const MAX_CORPUS_FILES: usize = 64;

/// Maximum bytes read per local corpus file (512 KiB).
const MAX_CORPUS_FILE_BYTES: u64 = 512 * 1024;

#[derive(Debug, Serialize, Deserialize)]
struct DocumentFileV1 {
    version: u32,
    text: String,
    language: String,
    goals: WritingGoals,
    personal_dictionary: Vec<String>,
    #[serde(default)]
    exact_dictionary: Vec<String>,
    #[serde(default)]
    style_guide: StyleGuide,
    #[serde(default)]
    snippets: SnippetCatalog,
}

pub(crate) struct LoadedDocument {
    pub doc: Document,
    pub rich_docx: Option<craft_wordmodel::Document>,
    pub language: String,
    pub goals: WritingGoals,
    pub personal_dict: PersonalDictionary,
    pub style_guide: StyleGuide,
    pub snippets: SnippetCatalog,
    pub format: &'static str,
}

pub(crate) fn save_document(path: &str, session: &Session) -> Result<&'static str, CmdError> {
    if path.trim().is_empty() {
        return Err(CmdError::Params("`path` must not be empty".to_owned()));
    }
    file_access::check_write(path).map_err(CmdError::Failed)?;

    let (format, payload, max_bytes, remedy) = if is_json_format(path) {
        let exact_dictionary = session.personal_dict().exact_words();
        let lower_only: Vec<String> = session
            .personal_dict()
            .words()
            .into_iter()
            .filter(|w| !exact_dictionary.contains(w))
            .collect();
        let record = DocumentFileV1 {
            version: FORMAT_VERSION,
            text: session.doc().text().to_owned(),
            language: session.language_tag().to_owned(),
            goals: *session.goals(),
            personal_dictionary: lower_only,
            exact_dictionary,
            style_guide: session.style_guide().clone(),
            snippets: session.snippets().clone(),
        };
        let bytes = serde_json::to_vec_pretty(&record)
            .map_err(|e| CmdError::Failed(format!("failed to serialize document: {e}")))?;
        (
            "grammarcraft.json",
            bytes,
            MAX_JSON_FILE_BYTES,
            "remove snippets, style rules or dictionary words, or save as .docx or .txt",
        )
    } else if is_docx_format(path) {
        craft_docx::set_application_name("GrammarCraft");
        let encoded = match session.rich_docx() {
            Some(word_doc) => craft_docx::write(word_doc),
            None => {
                let fallback = craft_wordmodel::Document::from_text(session.doc().text());
                craft_docx::write(&fallback)
            }
        };
        let bytes = encoded
            .map_err(|e| CmdError::Failed(format!("failed to encode docx `{path}`: {e}")))?;
        (
            "docx",
            bytes,
            MAX_DOCX_FILE_BYTES,
            "remove images or other large content, or save as .txt",
        )
    } else {
        (
            "plain_text",
            session.doc().text().as_bytes().to_vec(),
            MAX_OPEN_FILE_BYTES,
            "shorten the text",
        )
    };

    check_reopenable("the document", payload.len(), max_bytes, remedy)?;
    craft_atomic::atomic_write(Path::new(path), &payload)
        .map_err(|e| CmdError::Failed(format!("failed to write `{path}`: {e}")))?;
    Ok(format)
}

pub(crate) fn open_document(path: &str) -> Result<LoadedDocument, CmdError> {
    if path.trim().is_empty() {
        return Err(CmdError::Params("`path` must not be empty".to_owned()));
    }
    file_access::check_read(path).map_err(CmdError::Failed)?;

    if is_docx_format(path) {
        let raw = read_bounded(path, MAX_DOCX_FILE_BYTES)?;
        load_docx_document(path, &raw)
    } else if is_json_format(path) {
        let raw = read_bounded(path, MAX_JSON_FILE_BYTES)?;
        load_json_document(path, &raw)
    } else {
        let raw = read_bounded(path, MAX_OPEN_FILE_BYTES)?;
        load_plain_document(path, &raw)
    }
}

pub(crate) fn import_custom_dictionary(path: &str) -> Result<PersonalDictionary, CmdError> {
    if path.trim().is_empty() {
        return Err(CmdError::Params("`path` must not be empty".to_owned()));
    }
    file_access::check_read(path).map_err(CmdError::Failed)?;
    let raw = read_bounded(path, MAX_CUSTOM_FILE_BYTES as u64)?;
    Ok(PersonalDictionary::from_custom_dic_bytes(&raw)?)
}

pub(crate) fn export_custom_dictionary(
    path: &str,
    dict: &PersonalDictionary,
    utf16le: bool,
) -> Result<usize, CmdError> {
    if path.trim().is_empty() {
        return Err(CmdError::Params("`path` must not be empty".to_owned()));
    }
    file_access::check_write(path).map_err(CmdError::Failed)?;
    let bytes = if utf16le {
        dict.to_custom_dic_utf16le()
    } else {
        dict.to_custom_dic_utf8().into_bytes()
    };
    let len = bytes.len();
    let remedy = if utf16le {
        "remove words from the dictionary, or export it as utf8"
    } else {
        "remove words from the dictionary"
    };
    check_reopenable("the dictionary", len, MAX_CUSTOM_FILE_BYTES as u64, remedy)?;
    craft_atomic::atomic_write(Path::new(path), &bytes)
        .map_err(|e| CmdError::Failed(format!("failed to write `{path}`: {e}")))?;
    Ok(len)
}

const fn default_style_guide_version() -> u32 {
    FORMAT_VERSION
}

#[derive(Debug, Serialize, Deserialize)]
struct StyleGuideFileV1 {
    #[serde(default = "default_style_guide_version")]
    version: u32,
    rules: Vec<StyleRule>,
}

/// Serializes `guide` into bounded, versioned pretty JSON.
pub(crate) fn serialize_style_guide_json(guide: &StyleGuide) -> Result<String, CmdError> {
    let record = StyleGuideFileV1 {
        version: FORMAT_VERSION,
        rules: guide.rules().to_vec(),
    };
    let json = serde_json::to_string_pretty(&record)
        .map_err(|e| CmdError::Failed(format!("failed to serialize style guide: {e}")))?;
    if json.len() > MAX_STYLE_GUIDE_JSON_BYTES {
        return Err(CmdError::Failed(format!(
            "serialized style guide exceeds maximum size of {MAX_STYLE_GUIDE_JSON_BYTES} bytes"
        )));
    }
    Ok(json)
}

/// Parses and validates a [`StyleGuide`] from a raw JSON string within strict byte and rule bounds.
pub(crate) fn parse_style_guide_json(raw: &str) -> Result<StyleGuide, CmdError> {
    if raw.len() > MAX_STYLE_GUIDE_JSON_BYTES {
        return Err(CmdError::Params(format!(
            "style guide JSON exceeds maximum size of {MAX_STYLE_GUIDE_JSON_BYTES} bytes"
        )));
    }
    if raw.trim().is_empty() {
        return Err(CmdError::Params(
            "style guide JSON must not be empty".to_owned(),
        ));
    }
    parse_style_guide_bytes(raw.as_bytes(), "JSON input")
}

/// Atomically writes `guide` as JSON to `path` after checking write confinement.
pub(crate) fn export_style_guide_file(
    path: &str,
    guide: &StyleGuide,
) -> Result<(String, usize), CmdError> {
    if path.trim().is_empty() {
        return Err(CmdError::Params("`path` must not be empty".to_owned()));
    }
    file_access::check_write(path).map_err(CmdError::Failed)?;
    let json = serialize_style_guide_json(guide)?;
    let bytes = json.len();
    craft_atomic::atomic_write(Path::new(path), json.as_bytes())
        .map_err(|e| CmdError::Failed(format!("failed to write `{path}`: {e}")))?;
    Ok((json, bytes))
}

/// Reads and validates a [`StyleGuide`] JSON file at `path` under read confinement.
pub(crate) fn import_style_guide_file(path: &str) -> Result<StyleGuide, CmdError> {
    if path.trim().is_empty() {
        return Err(CmdError::Params("`path` must not be empty".to_owned()));
    }
    file_access::check_read(path).map_err(CmdError::Failed)?;
    let raw = read_bounded(path, MAX_STYLE_GUIDE_JSON_BYTES as u64)?;
    let text = std::str::from_utf8(&raw)
        .map_err(|e| CmdError::Params(format!("`{path}` is not valid UTF-8: {e}")))?;
    parse_style_guide_bytes(text.as_bytes(), &format!("`{path}`"))
}

fn parse_style_guide_bytes(raw: &[u8], source: &str) -> Result<StyleGuide, CmdError> {
    if raw.len() > MAX_STYLE_GUIDE_JSON_BYTES {
        return Err(CmdError::Params(format!(
            "style guide JSON in {source} exceeds maximum size of {MAX_STYLE_GUIDE_JSON_BYTES} bytes"
        )));
    }
    let parsed: StyleGuideFileV1 = serde_json::from_slice(raw)
        .map_err(|e| CmdError::Params(format!("invalid style guide JSON in {source}: {e}")))?;
    if parsed.version != FORMAT_VERSION {
        return Err(CmdError::Params(format!(
            "unsupported style guide format version {} in {source}",
            parsed.version
        )));
    }
    if parsed.rules.len() > MAX_STYLE_RULES {
        return Err(CmdError::Params(format!(
            "style guide in {source} exceeds maximum of {MAX_STYLE_RULES} rules"
        )));
    }
    let mut guide = StyleGuide::new();
    for rule in parsed.rules {
        let validated = StyleRule::new(&rule.id, rule.kind)?;
        validate_style_rule(&validated)?;
        if !guide.add_rule(validated)? {
            return Err(CmdError::Params(format!(
                "duplicate style rule id `{}` in {source}",
                rule.id.trim()
            )));
        }
    }
    Ok(guide)
}

/// Refuses a payload that the matching reader would reject as too large.
fn check_reopenable(what: &str, len: usize, max_bytes: u64, remedy: &str) -> Result<(), CmdError> {
    if len as u64 > max_bytes {
        return Err(CmdError::Failed(format!(
            "nothing was written: {what} would be {len} bytes, over the {} MiB limit for opening it again; {remedy}",
            max_bytes / (1024 * 1024)
        )));
    }
    Ok(())
}

fn read_bounded(path: &str, max_bytes: u64) -> Result<Vec<u8>, CmdError> {
    let file = std::fs::File::open(path)
        .map_err(|e| CmdError::Failed(format!("failed to open `{path}`: {e}")))?;
    let mut raw = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut raw)
        .map_err(|e| CmdError::Failed(format!("failed to read `{path}`: {e}")))?;
    if (raw.len() as u64) > max_bytes {
        return Err(CmdError::Params(format!(
            "file `{path}` exceeds maximum size of {max_bytes} bytes"
        )));
    }
    Ok(raw)
}

fn load_docx_document(path: &str, raw: &[u8]) -> Result<LoadedDocument, CmdError> {
    let word_doc = craft_docx::read(raw)
        .map_err(|e| CmdError::Params(format!("invalid docx `{path}`: {e}")))?;
    let text = word_doc.plain_text(craft_wordmodel::StoryRef::Body);
    if text.len() > MAX_DOCUMENT_BYTES {
        return Err(CmdError::Params(format!(
            "the document text is longer than {MAX_DOCUMENT_BYTES} bytes"
        )));
    }
    let mut doc = Document::new();
    if !text.trim().is_empty() {
        doc.set_text(&text)?;
    }
    Ok(LoadedDocument {
        doc,
        rich_docx: Some(word_doc),
        language: "en-US".to_owned(),
        goals: WritingGoals::default(),
        personal_dict: PersonalDictionary::new(),
        style_guide: StyleGuide::new(),
        snippets: SnippetCatalog::new(),
        format: "docx",
    })
}

fn load_json_document(path: &str, raw: &[u8]) -> Result<LoadedDocument, CmdError> {
    let parsed: DocumentFileV1 = serde_json::from_slice(raw)
        .map_err(|e| CmdError::Params(format!("invalid document JSON in `{path}`: {e}")))?;
    if parsed.version != FORMAT_VERSION {
        return Err(CmdError::Params(format!(
            "unsupported document format version {} in `{path}`",
            parsed.version
        )));
    }
    let mut doc = Document::new();
    doc.replace_text(&parsed.text)?;
    let mut personal_dict = PersonalDictionary::new();
    for term in &parsed.personal_dictionary {
        personal_dict.add(term)?;
    }
    for term in &parsed.exact_dictionary {
        personal_dict.add_with_case(term, true)?;
    }
    let language = if parsed.language.trim().is_empty() {
        "en-US".to_owned()
    } else {
        parsed.language
    };
    Ok(LoadedDocument {
        doc,
        rich_docx: None,
        language,
        goals: parsed.goals,
        personal_dict,
        style_guide: parsed.style_guide,
        snippets: parsed.snippets,
        format: "grammarcraft.json",
    })
}

fn load_plain_document(path: &str, raw: &[u8]) -> Result<LoadedDocument, CmdError> {
    let text = std::str::from_utf8(raw)
        .map_err(|e| CmdError::Params(format!("`{path}` is not valid UTF-8: {e}")))?;
    let mut doc = Document::new();
    doc.replace_text(text)?;
    Ok(LoadedDocument {
        doc,
        rich_docx: None,
        language: "en-US".to_owned(),
        goals: WritingGoals::default(),
        personal_dict: PersonalDictionary::new(),
        style_guide: StyleGuide::new(),
        snippets: SnippetCatalog::new(),
        format: "plain_text",
    })
}

fn is_json_format(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".grammarcraft.json") || lower.ends_with(".json")
}

fn is_docx_format(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".docx")
}

pub(crate) fn load_local_corpus(
    directory: &str,
) -> Result<Vec<grammarcraft_rules::LocalCorpusDoc>, CmdError> {
    let trimmed = directory.trim();
    if trimmed.is_empty() {
        return Err(CmdError::Params("`directory` must not be empty".to_owned()));
    }
    file_access::check_read(trimmed).map_err(CmdError::Failed)?;

    let dir_path = Path::new(trimmed);
    let entries = std::fs::read_dir(dir_path).map_err(|e| {
        CmdError::Failed(format!("failed to read corpus directory `{trimmed}`: {e}"))
    })?;

    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| CmdError::Failed(format!("directory entry error: {e}")))?;
        let path = entry.path();
        if path.is_file() && is_corpus_text_file(&path) {
            paths.push(path);
        }
    }
    paths.sort();

    let mut docs = Vec::new();
    for path in paths.into_iter().take(MAX_CORPUS_FILES) {
        let path_str = path.to_string_lossy();
        file_access::check_read(&path_str).map_err(CmdError::Failed)?;
        let file = std::fs::File::open(&path).map_err(|e| {
            CmdError::Failed(format!("failed to open corpus file `{path_str}`: {e}"))
        })?;
        let mut raw = Vec::new();
        file.take(MAX_CORPUS_FILE_BYTES + 1)
            .read_to_end(&mut raw)
            .map_err(|e| {
                CmdError::Failed(format!("failed to read corpus file `{path_str}`: {e}"))
            })?;
        if raw.len() as u64 > MAX_CORPUS_FILE_BYTES {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(&raw) {
            let source_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path_str.into_owned());
            docs.push(grammarcraft_rules::LocalCorpusDoc {
                source_name,
                text: text.to_owned(),
            });
        }
    }
    Ok(docs)
}

fn is_corpus_text_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "txt" | "md"))
}
