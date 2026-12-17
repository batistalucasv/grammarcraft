use std::io::{self, Read};
use std::process::ExitCode;

use grammarcraft_engine::{MAX_DOCUMENT_BYTES, Session};
use serde_json::{Value, json};

const TRANSLATE_USAGE: &str = "\
grammarcraft-cli translate — translate text via grammarcraft-engine

USAGE:
  grammarcraft-cli translate --target <en|pt-BR|es> (--text <TEXT> | --stdin) [--format json|text]

OPTIONS:
  --target <TAG>   target language tag (en, pt-BR, es)
  --text <TEXT>    inline UTF-8 text to translate (max MAX_DOCUMENT_BYTES)
  --stdin          read UTF-8 text from stdin (max MAX_DOCUMENT_BYTES)
  --format <FMT>   output format: json (default) or text
  -h, --help       print this help
";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum TranslateFormat {
    #[default]
    Json,
    Text,
}

impl TranslateFormat {
    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "text" => Ok(Self::Text),
            other => Err(format!(
                "unsupported `translate` format `{other}` (expected `json` or `text`)\n\n{TRANSLATE_USAGE}"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InputSource {
    Text(String),
    Stdin,
}

#[derive(Debug, Default)]
struct TranslateArgs {
    target: Option<String>,
    source: Option<InputSource>,
    format: TranslateFormat,
    help: bool,
}

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    let mut parsed = parse_args(args)?;
    if parsed.help {
        print!("{TRANSLATE_USAGE}");
        return Ok(ExitCode::SUCCESS);
    }

    let target = parsed.target.take().ok_or_else(|| {
        format!("`translate` requires `--target <en|pt-BR|es>`\n\n{TRANSLATE_USAGE}")
    })?;
    let source = parsed.source.take().ok_or_else(|| {
        format!("`translate` requires `--text <TEXT>` or `--stdin`\n\n{TRANSLATE_USAGE}")
    })?;

    let text = match source {
        InputSource::Text(text) => {
            if text.len() > MAX_DOCUMENT_BYTES {
                return Err(format!(
                    "`--text` input exceeds maximum size of {MAX_DOCUMENT_BYTES} bytes"
                ));
            }
            text
        }
        InputSource::Stdin => read_bounded_stdin()?,
    };

    let mut session = Session::new();
    if !text.is_empty()
        && let Err(err) = session.run("doc.set_text", &json!({ "text": text }))
    {
        eprintln!("error: {err}");
        return Ok(ExitCode::FAILURE);
    }
    if let Err(err) = session.run(
        "translate.configure",
        &json!({
            "enabled": true,
            "target_lang": target,
        }),
    ) {
        eprintln!("error: {err}");
        return Ok(ExitCode::FAILURE);
    }
    let result = match session.run(
        "translate.live",
        &json!({
            "text": text,
            "apply": false,
        }),
    ) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("error: {err}");
            return Ok(ExitCode::FAILURE);
        }
    };

    match parsed.format {
        TranslateFormat::Json => {
            let payload = json!({
                "source_text": result.get("source_text").cloned().unwrap_or(Value::Null),
                "translated_text": result.get("translated_text").cloned().unwrap_or(Value::Null),
                "source_lang": result.get("source_lang").cloned().unwrap_or(Value::Null),
                "target_lang": result.get("target_lang").cloned().unwrap_or(Value::Null),
                "provider": result.get("backend").cloned().unwrap_or(Value::Null),
                "coverage": result.get("coverage").cloned().unwrap_or(Value::Null),
                "partial": result.get("partial").cloned().unwrap_or(Value::Null),
                "unchanged": result.get("unchanged").cloned().unwrap_or(Value::Null),
            });
            let line = serde_json::to_string(&payload)
                .map_err(|err| format!("failed to format translation JSON: {err}"))?;
            println!("{line}");
        }
        TranslateFormat::Text => {
            if result.get("partial").and_then(Value::as_bool) == Some(true) {
                let pct = result
                    .get("coverage")
                    .and_then(Value::as_f64)
                    .map_or(0, |c| (c * 100.0).floor() as u32);
                eprintln!(
                    "warning: partial phrasebook translation ({pct}% of words); untranslated words were left as-is"
                );
            } else if result.get("unchanged").and_then(Value::as_bool) == Some(true) {
                eprintln!("warning: source and target languages match; text returned unchanged");
            }
            let translated = result
                .get("translated_text")
                .and_then(Value::as_str)
                .unwrap_or("");
            if translated.ends_with('\n') {
                print!("{translated}");
            } else {
                println!("{translated}");
            }
        }
    }

    Ok(ExitCode::SUCCESS)
}

fn normalize_target(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "en" => Ok("en".to_owned()),
        "pt-br" => Ok("pt-BR".to_owned()),
        "es" => Ok("es".to_owned()),
        _ => Err(format!(
            "unsupported `--target` `{}` (expected `en`, `pt-BR`, or `es`)\n\n{TRANSLATE_USAGE}",
            raw.trim()
        )),
    }
}

fn read_bounded_stdin() -> Result<String, String> {
    let limit = u64::try_from(MAX_DOCUMENT_BYTES)
        .map_err(|_| "document byte limit exceeds u64".to_owned())?;
    let mut buf = Vec::new();
    io::stdin()
        .take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|err| format!("failed to read stdin: {err}"))?;
    if buf.len() > MAX_DOCUMENT_BYTES {
        return Err(format!(
            "stdin input exceeds maximum size of {MAX_DOCUMENT_BYTES} bytes"
        ));
    }
    String::from_utf8(buf).map_err(|err| format!("stdin is not valid UTF-8: {err}"))
}

fn parse_args(args: &[String]) -> Result<TranslateArgs, String> {
    let mut parsed = TranslateArgs::default();
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                parsed.help = true;
                return Ok(parsed);
            }
            "--stdin" => set_source(&mut parsed.source, InputSource::Stdin)?,
            "--text" => {
                let val = next_val(args, &mut i, "--text")?;
                set_source(&mut parsed.source, InputSource::Text(val.to_owned()))?;
            }
            other if other.starts_with("--text=") => {
                let val = other.trim_start_matches("--text=");
                set_source(&mut parsed.source, InputSource::Text(val.to_owned()))?;
            }
            "--target" => {
                let val = next_val(args, &mut i, "--target")?;
                parsed.target = Some(normalize_target(val)?);
            }
            other if other.starts_with("--target=") => {
                let val = other.trim_start_matches("--target=");
                parsed.target = Some(normalize_target(val)?);
            }
            "--format" => {
                let val = next_val(args, &mut i, "--format")?;
                parsed.format = TranslateFormat::parse(val)?;
            }
            other if other.starts_with("--format=") => {
                parsed.format = TranslateFormat::parse(other.trim_start_matches("--format="))?;
            }
            other => {
                return Err(format!(
                    "unknown translate option `{other}`\n\n{TRANSLATE_USAGE}"
                ));
            }
        }
        i += 1;
    }
    Ok(parsed)
}

fn set_source(slot: &mut Option<InputSource>, next: InputSource) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!(
            "specify only one of --text or --stdin\n\n{TRANSLATE_USAGE}"
        ));
    }
    *slot = Some(next);
    Ok(())
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("`{flag}` requires a value\n\n{TRANSLATE_USAGE}"))
}
