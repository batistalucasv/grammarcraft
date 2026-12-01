use std::io::{self, Read};
use std::process::ExitCode;

use grammarcraft_engine::{MAX_DOCUMENT_BYTES, Session};
use serde_json::json;

const CLARITY_TONE_USAGE: &str = "\
grammarcraft-cli clarity-tone — Phase 5 decoupled Clarity & Tone analyzer (off-hot-path)

USAGE:
  grammarcraft-cli clarity-tone (--text <TEXT> | --stdin) [--lang <TAG>] [--no-clarity] [--no-tone] [--format json|text]
  grammarcraft-cli clarity-tone -h | --help
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Json,
    Text,
}

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    let mut text: Option<String> = None;
    let mut read_stdin = false;
    let mut lang: Option<String> = None;
    let mut include_clarity = true;
    let mut include_tone = true;
    let mut format = OutputFormat::Json;

    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" | "help" => {
                print!("{CLARITY_TONE_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--text" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "`--text` requires a value".to_owned())?;
                text = Some(val.clone());
            }
            "--stdin" => read_stdin = true,
            "--lang" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "`--lang` requires a value".to_owned())?;
                lang = Some(val.clone());
            }
            "--no-clarity" => include_clarity = false,
            "--no-tone" => include_tone = false,
            "--format" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "`--format` requires `json` or `text`".to_owned())?;
                format = match val.trim().to_ascii_lowercase().as_str() {
                    "json" => OutputFormat::Json,
                    "text" => OutputFormat::Text,
                    other => {
                        return Err(format!(
                            "unsupported `--format` `{other}` (expected `json` or `text`)"
                        ));
                    }
                };
            }
            other => return Err(format!("unknown `clarity-tone` option `{other}`")),
        }
        i += 1;
    }

    if text.is_some() && read_stdin {
        return Err("cannot combine `--text` and `--stdin`".to_owned());
    }
    let resolved_text = if read_stdin {
        let mut buf = String::new();
        let limit = u64::try_from(MAX_DOCUMENT_BYTES + 1).unwrap_or(u64::MAX);
        io::stdin()
            .take(limit)
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed reading stdin: {e}"))?;
        if buf.len() > MAX_DOCUMENT_BYTES {
            return Err(format!(
                "stdin exceeds MAX_DOCUMENT_BYTES ({MAX_DOCUMENT_BYTES})"
            ));
        }
        buf
    } else if let Some(t) = text {
        t
    } else {
        return Err(format!(
            "`clarity-tone` requires `--text <TEXT>` or `--stdin`\n\n{CLARITY_TONE_USAGE}"
        ));
    };

    let mut session = Session::new();
    let mut params = json!({
        "text": resolved_text,
        "include_clarity": include_clarity,
        "include_tone": include_tone,
        "include_inclusive_formality": include_clarity,
        "include_regional_variants": include_clarity,
    });
    if let Some(tag) = lang
        && let Some(obj) = params.as_object_mut()
    {
        obj.insert("lang".to_owned(), json!(tag));
    }

    let report = session
        .run("review.clarity_tone", &params)
        .map_err(|e| e.to_string())?;
    match format {
        OutputFormat::Json => {
            let pretty = serde_json::to_string_pretty(&report)
                .map_err(|e| format!("failed formatting JSON: {e}"))?;
            println!("{pretty}");
        }
        OutputFormat::Text => {
            let issue_count = report["issues"].as_array().map_or(0, Vec::len);
            let flesch = report["readability"]["flesch_reading_ease"]
                .as_f64()
                .unwrap_or(0.0);
            let tones: Vec<&str> = report["tone"]["dominant"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            v.get("kind")
                                .and_then(|k| k.as_str())
                                .or_else(|| v.as_str())
                        })
                        .collect()
                })
                .unwrap_or_default();
            println!(
                "language={} flesch={:.1} tones=[{}] clarity_issues={}",
                report["language"].as_str().unwrap_or(""),
                flesch,
                tones.join(","),
                issue_count
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}
