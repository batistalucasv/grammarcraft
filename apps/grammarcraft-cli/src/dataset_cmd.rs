use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use grammarcraft_engine::MAX_DOCUMENT_BYTES;
use grammarcraft_engine::dataset::{
    CorruptionConfig, dataset_report_json, dataset_to_jsonl, eval_frozen_json,
    generate_dataset_report, parse_corpus_lines, parse_language_filter, tag_pair_json,
};

const DATASET_USAGE: &str = "\
grammarcraft-cli dataset — Phase 2 clean-room synthetic data & GECToR edit-tag pipeline

USAGE:
  grammarcraft-cli dataset generate [--lang <pt-BR|en-US|all>] [--seed <N>] [--variants <N>] [--clean-keep <PCT>] [--corpus <PATH> --corpus-lang <pt-BR|en-US> --license <SPDX>] [--out <PATH>] [--format summary|jsonl]
  grammarcraft-cli dataset tag --src <TEXT> --tgt <TEXT> [--format json|text]
  grammarcraft-cli dataset eval-frozen [--lang <pt-BR|en-US|all>] [--seed <N>] [--format json|text]
  grammarcraft-cli dataset -h | --help
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GenerateFormat {
    Summary,
    Jsonl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputKind {
    Json,
    Text,
}

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        print!("{DATASET_USAGE}");
        return Ok(ExitCode::SUCCESS);
    };
    match sub {
        "-h" | "--help" | "help" => {
            print!("{DATASET_USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        "generate" => run_generate(&args[1..]),
        "tag" => run_tag(&args[1..]),
        "eval-frozen" => run_eval_frozen(&args[1..]),
        other => Err(format!(
            "unknown `dataset` subcommand `{other}`\n\n{DATASET_USAGE}"
        )),
    }
}

fn take_opt_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("`{flag}` requires a value\n\n{DATASET_USAGE}"))
}

fn run_generate(args: &[String]) -> Result<ExitCode, String> {
    let mut lang: Option<String> = None;
    let mut seed: Option<u64> = None;
    let mut variants: Option<usize> = None;
    let mut clean_keep: Option<u8> = None;
    let mut corpus_path: Option<PathBuf> = None;
    let mut corpus_lang: Option<String> = None;
    let mut license: Option<String> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut format = GenerateFormat::Summary;

    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{DATASET_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--lang" => lang = Some(take_opt_val(args, &mut i, "--lang")?.to_owned()),
            "--seed" => {
                let raw = take_opt_val(args, &mut i, "--seed")?;
                seed = Some(
                    raw.parse::<u64>()
                        .map_err(|e| format!("invalid `--seed`: {e}"))?,
                );
            }
            "--variants" => {
                let raw = take_opt_val(args, &mut i, "--variants")?;
                variants = Some(
                    raw.parse::<usize>()
                        .map_err(|e| format!("invalid `--variants`: {e}"))?,
                );
            }
            "--clean-keep" => {
                let raw = take_opt_val(args, &mut i, "--clean-keep")?;
                clean_keep = Some(
                    raw.parse::<u8>()
                        .map_err(|e| format!("invalid `--clean-keep`: {e}"))?,
                );
            }
            "--corpus" => {
                corpus_path = Some(PathBuf::from(take_opt_val(args, &mut i, "--corpus")?))
            }
            "--corpus-lang" => {
                corpus_lang = Some(take_opt_val(args, &mut i, "--corpus-lang")?.to_owned());
            }
            "--license" => license = Some(take_opt_val(args, &mut i, "--license")?.to_owned()),
            "--out" => out_path = Some(PathBuf::from(take_opt_val(args, &mut i, "--out")?)),
            "--format" => {
                let raw = take_opt_val(args, &mut i, "--format")?;
                format = match raw.trim().to_ascii_lowercase().as_str() {
                    "summary" | "json" => GenerateFormat::Summary,
                    "jsonl" => GenerateFormat::Jsonl,
                    other => {
                        return Err(format!(
                            "unsupported generate `--format` `{other}` (expected `summary` or `jsonl`)"
                        ));
                    }
                };
            }
            other => return Err(format!("unknown `dataset generate` option `{other}`")),
        }
        i += 1;
    }

    let filter = parse_language_filter(lang.as_deref()).map_err(|e| e.to_string())?;
    let custom_seeds = if let Some(path) = corpus_path {
        let c_lang = corpus_lang
            .ok_or_else(|| "`--corpus` requires `--corpus-lang <pt-BR|en-US>`".to_owned())?;
        let spdx = license.ok_or_else(|| {
            "`--corpus` requires `--license <SPDX>` (for example `CC-BY-4.0`, `CC0-1.0`, `MIT`)"
                .to_owned()
        })?;
        let raw = read_bounded_corpus(&path)?;
        Some(parse_corpus_lines(&raw, &c_lang, &spdx).map_err(|e| e.to_string())?)
    } else {
        None
    };

    let defaults = CorruptionConfig::default();
    let cfg = CorruptionConfig {
        seed: seed.unwrap_or(defaults.seed),
        variants_per_sentence: variants
            .unwrap_or(defaults.variants_per_sentence)
            .clamp(1, 16),
        clean_keep_percent: clean_keep.unwrap_or(defaults.clean_keep_percent).min(50),
        max_corruptions_per_sample: defaults.max_corruptions_per_sample,
        language_filter: filter,
    };

    let dataset = generate_dataset_report(&cfg, custom_seeds);
    let summary_json = dataset_report_json(&dataset, false);

    if let Some(dest) = out_path {
        let jsonl = dataset_to_jsonl(&dataset).map_err(|e| e.to_string())?;
        std::fs::write(&dest, jsonl)
            .map_err(|e| format!("failed writing dataset to `{}`: {e}", dest.display()))?;
    }

    match format {
        GenerateFormat::Summary => {
            let line = serde_json::to_string_pretty(&summary_json)
                .map_err(|e| format!("failed serializing dataset summary: {e}"))?;
            println!("{line}");
        }
        GenerateFormat::Jsonl => {
            let jsonl = dataset_to_jsonl(&dataset).map_err(|e| e.to_string())?;
            print!("{jsonl}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn read_bounded_corpus(path: &PathBuf) -> Result<String, String> {
    let file =
        File::open(path).map_err(|e| format!("failed opening corpus `{}`: {e}", path.display()))?;
    let limit = u64::try_from(MAX_DOCUMENT_BYTES + 1).unwrap_or(u64::MAX);
    let mut raw = String::new();
    file.take(limit)
        .read_to_string(&mut raw)
        .map_err(|e| format!("failed reading corpus `{}`: {e}", path.display()))?;
    if raw.len() > MAX_DOCUMENT_BYTES {
        return Err(format!(
            "corpus file `{}` exceeds MAX_DOCUMENT_BYTES ({MAX_DOCUMENT_BYTES})",
            path.display()
        ));
    }
    Ok(raw)
}

fn run_tag(args: &[String]) -> Result<ExitCode, String> {
    let mut src: Option<String> = None;
    let mut tgt: Option<String> = None;
    let mut format = OutputKind::Json;
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{DATASET_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--src" => src = Some(take_opt_val(args, &mut i, "--src")?.to_owned()),
            "--tgt" => tgt = Some(take_opt_val(args, &mut i, "--tgt")?.to_owned()),
            "--format" => format = parse_output_kind(take_opt_val(args, &mut i, "--format")?)?,
            other => return Err(format!("unknown `dataset tag` option `{other}`")),
        }
        i += 1;
    }
    let src_val = src.ok_or_else(|| "`dataset tag` requires `--src <TEXT>`".to_owned())?;
    let tgt_val = tgt.ok_or_else(|| "`dataset tag` requires `--tgt <TEXT>`".to_owned())?;
    let result = tag_pair_json(&src_val, &tgt_val).map_err(|e| e.to_string())?;

    match format {
        OutputKind::Json => {
            let formatted = serde_json::to_string_pretty(&result)
                .map_err(|e| format!("failed formatting JSON: {e}"))?;
            println!("{formatted}");
        }
        OutputKind::Text => {
            let tokens = result["source_tokens"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let tags = result["first_pass_tags"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            println!(
                "exact_match={}",
                result["exact_match"].as_bool().unwrap_or(false)
            );
            if let Some(first_tag) = tags.first().and_then(|v| v.as_str()) {
                println!("$START\t{first_tag}");
            }
            for (idx, tok) in tokens.iter().enumerate() {
                let t = tok.as_str().unwrap_or("");
                let tag = tags
                    .get(idx + 1)
                    .and_then(|v| v.as_str())
                    .unwrap_or("$KEEP");
                println!("{t}\t{tag}");
            }
            println!(
                "reconstructed={}",
                result["reconstructed"].as_str().unwrap_or("")
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_eval_frozen(args: &[String]) -> Result<ExitCode, String> {
    let mut lang: Option<String> = None;
    let mut seed: Option<u64> = None;
    let mut format = OutputKind::Json;
    let mut i = 0usize;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{DATASET_USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--lang" => lang = Some(take_opt_val(args, &mut i, "--lang")?.to_owned()),
            "--seed" => {
                let raw = take_opt_val(args, &mut i, "--seed")?;
                seed = Some(
                    raw.parse::<u64>()
                        .map_err(|e| format!("invalid `--seed`: {e}"))?,
                );
            }
            "--format" => format = parse_output_kind(take_opt_val(args, &mut i, "--format")?)?,
            other => return Err(format!("unknown `dataset eval-frozen` option `{other}`")),
        }
        i += 1;
    }
    let filter = parse_language_filter(lang.as_deref()).map_err(|e| e.to_string())?;
    let report = eval_frozen_json(filter, seed.unwrap_or(CorruptionConfig::default().seed));

    match format {
        OutputKind::Json => {
            let formatted = serde_json::to_string_pretty(&report)
                .map_err(|e| format!("failed formatting JSON: {e}"))?;
            println!("{formatted}");
        }
        OutputKind::Text => {
            println!(
                "frozen_digest={} samples={} tp={} fp={} fn={} P={:.4} R={:.4} F0.5={:.4}",
                report["frozen_manifest_digest"].as_str().unwrap_or(""),
                report["evaluated_samples"].as_u64().unwrap_or(0),
                report["overall"]["tp"].as_u64().unwrap_or(0),
                report["overall"]["fp"].as_u64().unwrap_or(0),
                report["overall"]["fn"].as_u64().unwrap_or(0),
                report["overall"]["precision"].as_f64().unwrap_or(0.0),
                report["overall"]["recall"].as_f64().unwrap_or(0.0),
                report["overall"]["f05"].as_f64().unwrap_or(0.0),
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn parse_output_kind(raw: &str) -> Result<OutputKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "json" => Ok(OutputKind::Json),
        "text" => Ok(OutputKind::Text),
        other => Err(format!(
            "unsupported `--format` `{other}` (expected `json` or `text`)"
        )),
    }
}
